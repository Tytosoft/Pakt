#!/usr/bin/env bash
# shellcheck disable=SC2329  # cases and checks are called by name (case_$f, check …)
# End-to-end test of the installer on fresh systems: a container with systemd (Debian/Ubuntu) in which the loader
# pakt-installer.sh runs as root like at an operator's site, installs Docker itself and starts Pakt.
# Usage: tools/installer-e2e.sh [debian|ubuntu|debian12|ubuntu22] [a b c f g] [--keep]
#   debian = debian:13 (default), ubuntu = ubuntu:24.04, debian12 = debian:12, ubuntu22 = ubuntu:22.04
#   Cases (all if none is given):
#     a  questions at a terminal (expect in the test container, terminal output with colours and progress bar):
#        internal network, FQDN pakt.test.local, internal CA, port 443 in use -> 8443, create key, no automatic
#        security updates
#     b  options only, no terminal (plain output): --location internet --tls internal --domain pakt.test.local --backup-key age1…
#     c  repetition of (a) after "docker compose down" with only Enter keys (PAKT_TTY file)
#     f  no direct internet access (--internal network), proxy (squid) as an answer at the terminal
#     g  like (f) without proxy and without terminal -> abort with the list of addresses
#   --keep   keep containers, networks and volumes at the end (for debugging)
# The installer runs with --lang de (the checks look for German texts); logs are stored without escape sequences.
# Needs Docker (amd64) and internet access; each case takes several minutes. Not part of tools/check.sh alle.
# Images: pakt:<V> and pakt-backup:<V> (V = PAKT_E2E_VERSION, default 9.9.0) are built once from the working tree
# and cached as pakt-<V>-amd64.tar in PAKT_E2E_CACHE (default target/installer-e2e); delete the file to rebuild.
# Logs of the runs end up in PAKT_E2E_CACHE/logs/<run>/.
# Signed with a throwaway key; deploy/cosign.pub stays untouched. Only containers, networks and volumes with the
# prefix pakt-e2e-<system>-<PID> are created and removed again at the end; the image pakt-e2e-system:<system> stays as
# a cache. The test system is a fresh Debian/Ubuntu plus expect (tools/installer-e2e/Dockerfile); the installer itself
# uses neither expect nor tcl. On the development machine only bash, docker, openssl and python3 tools/release.py run.
set -uo pipefail
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
V="${PAKT_E2E_VERSION:-9.9.0}"
cache="${PAKT_E2E_CACHE:-$root/target/installer-e2e}"
FQDN=pakt.test.local

system=debian cases=() keep=""
for a in "$@"; do
    case "$a" in
        debian | ubuntu | debian12 | ubuntu22) system="$a" ;;
        a | b | c | f | g) cases+=("$a") ;;
        --keep) keep=1 ;;
        -h | --help) sed -n '2,/^set -uo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) echo "Unknown argument: $a (help: --help)" >&2; exit 2 ;;
    esac
done
[ "${#cases[@]}" -gt 0 ] || cases=(a b c f g)
case "$system" in
    debian) base=debian:13 ;;
    ubuntu) base=ubuntu:24.04 ;;
    debian12) base=debian:12 ;;
    ubuntu22) base=ubuntu:22.04 ;;
esac
[ "$(uname -m)" = x86_64 ] || { echo "amd64 (x86_64) only." >&2; exit 2; }

P="pakt-e2e-$system-$$"
mkdir -p "$cache/logs"
T="$(mktemp -d "$cache/run.XXXXXX")"
logs="$cache/logs/$P"
mkdir -p "$logs"
SYSIMAGE="pakt-e2e-system:$system"

# ---------------------------------------------------------------- Clean up (only what this run created)
container=() volumes=() netze=()
clean_up() {
    local i
    if [ -n "$keep" ]; then
        echo "Kept: containers ${container[*]:-–}; volumes ${volumes[*]:-–}; networks ${netze[*]:-–}; run $T"
        return 0
    fi
    # Backwards: sidecars (in the network of a test container) before the test container
    for ((i = ${#container[@]} - 1; i >= 0; i--)); do docker rm -f -v "${container[$i]}" >/dev/null 2>&1; done
    for i in "${volumes[@]}"; do docker volume rm "$i" >/dev/null 2>&1; done
    for i in "${netze[@]}"; do docker network rm "$i" >/dev/null 2>&1; done
    rm -rf "$T"
}
trap clean_up EXIT
trap 'exit 130' INT TERM

abort() { echo "Preparation failed: $*" >&2; exit 1; }
step() { printf '== %s\n' "$*"; }

# ---------------------------------------------------------------- Preparation: images, key, release folder
images_archive() {
    local tar="$cache/pakt-$V-amd64.tar"
    if [ ! -f "$tar" ]; then
        step "Images pakt:$V and pakt-backup:$V from the working tree (once, takes a while)" >&2
        docker image inspect "pakt:$V" >/dev/null 2>&1 \
            || docker build -q -f "$root/deploy/Dockerfile" -t "pakt:$V" "$root" >/dev/null || abort "Build of pakt:$V"
        docker image inspect "pakt-backup:$V" >/dev/null 2>&1 \
            || docker build -q -f "$root/tools/Dockerfile.backup" -t "pakt-backup:$V" "$root/tools" >/dev/null || abort "Build of pakt-backup:$V"
        docker save -o "$tar.tmp" "pakt:$V" "pakt-backup:$V" || abort "docker save"
        mv "$tar.tmp" "$tar"
    fi
    printf '%s' "$tar"
}

release_folder() {
    local tar rel="$T/rel" k="$T/key"
    tar="$(images_archive)" || exit 1
    step "Release folder with throwaway key"
    mkdir -p "$rel/download" "$rel/updates/pakt" "$k"
    openssl genpkey -algorithm EC -pkeyopt ec_paramgen_curve:P-256 -out "$k/key.pem" 2>/dev/null || abort "key"
    openssl pkey -in "$k/key.pem" -pubout -out "$k/pub.pem" || abort "key"
    ln "$tar" "$rel/download/pakt-$V-amd64.tar" 2>/dev/null || cp "$tar" "$rel/download/pakt-$V-amd64.tar" || abort "archive"
    # Package from a copy of the files release.py bundle includes; in it deploy/cosign.pub = throwaway key
    # (server-setup.sh verifies the archive with it a second time). The real deploy/cosign.pub stays untouched,
    # deploy/.env is never copied. The whole docs/ folder is copied, so the list of documents is up to release.py.
    local q="$T/source" d
    for d in deploy/compose.yaml deploy/Caddyfile deploy/.env.example deploy/update.sh deploy/server-setup.sh \
        deploy/installer-lib.sh deploy/tls/.keep tools/postgres-init.sh tools/Dockerfile.backup tools/backup.sh \
        tools/restore-db.sh LICENSE THIRD-PARTY-LICENSES.txt; do
        if [ ! -e "$root/$d" ]; then
            # Same as release.py bundle: LICENSE and THIRD-PARTY-LICENSES.txt are optional there.
            case "$d" in LICENSE | THIRD-PARTY-LICENSES.txt) continue ;; *) abort "$d missing" ;; esac
        fi
        install -D -m 644 "$root/$d" "$q/$d" || abort "copy $d"
    done
    cp -a "$root/docs" "$q/docs" || abort "copy docs"
    install -m 644 "$k/pub.pem" "$q/deploy/cosign.pub"
    python3 -I "$root/tools/release.py" bundle "$q" "$rel/download/pakt-deploy-$V.zip" || abort "release.py bundle"
    printf '{"latest": "%s"}\n' "$V" > "$rel/updates/pakt/update.json"
    for f in "pakt-$V-amd64.tar" "pakt-deploy-$V.zip"; do
        openssl dgst -sha256 -sign "$k/key.pem" "$rel/download/$f" | base64 -w0 > "$rel/download/$f.sig" || abort "signature $f"
    done
    python3 -I "$root/tools/release.py" installer "$root" "$T/pakt-installer.sh" --base-url "http://$P-web:8000" \
        --cosign-pub "$k/pub.pem" || abort "release.py installer"
    rm -f "$k/key.pem"
    # Public age key for the option cases (the secret one is discarded right away)
    AGEPUB="$(docker run --rm --network none --log-driver none --entrypoint age-keygen "pakt-backup:$V" 2>/dev/null \
        | sed -n 's/^# public key: //p')"
    [[ "$AGEPUB" =~ ^age1[0-9a-z]{58}$ ]] || abort "age key"
}

network() { netze+=("$1"); docker network create "${@:2}" "$1" >/dev/null || abort "network $1"; }

infrastruktur() {
    local f intern=""
    for f in "${cases[@]}"; do case "$f" in f | g) intern=1 ;; esac; done
    step "System image $SYSIMAGE ($base), networks, download server"
    docker build -q --build-arg "BASE=$base" -t "$SYSIMAGE" "$root/tools/installer-e2e" >/dev/null || abort "system image"
    network "$P-net"
    container+=("$P-web")
    docker run -d --name "$P-web" --network "$P-net" -v "$T/rel:/srv:ro" -w /srv python:3-slim \
        python -m http.server 8000 >/dev/null || abort "download server"
    [ -n "$intern" ] || return 0
    # Without direct access: test container only in the internal network; the download server is there too (like a
    # release page allowed by the IT team), everything else only via the proxy.
    network "$P-intern" --internal
    docker network connect "$P-intern" "$P-web" || abort "download server in the internal network"
    cat > "$T/squid.conf" <<'EOF'
http_port 3128
acl testnetz src 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16
acl SSL_ports port 443
acl CONNECT method CONNECT
http_access deny CONNECT !SSL_ports
http_access allow testnetz
http_access deny all
cache deny all
EOF
    chmod 644 "$T/squid.conf"
    container+=("$P-squid")
    docker run -d --name "$P-squid" --network "$P-net" -v "$T/squid.conf:/etc/squid/squid.conf:ro" ubuntu/squid >/dev/null \
        || abort "squid"
    docker network connect "$P-intern" "$P-squid" || abort "squid in the internal network"
    sleep 3
    [ "$(docker inspect -f '{{.State.Running}}' "$P-squid" 2>/dev/null)" = true ] || abort "squid is not running:  $(docker logs --tail 5 "$P-squid" 2>&1)"
}

# system_start NAME NETWORK: fresh system with systemd, loader to /root
system_start() {
    local name="$1" stand=""
    # Docker inside the system needs a file system without overlayfs below it (whiteouts): own volumes for its data
    volumes+=("$name-docker" "$name-containerd")
    docker volume create "$name-docker" >/dev/null || return 1
    docker volume create "$name-containerd" >/dev/null || return 1
    container+=("$name")
    docker run -d --name "$name" --hostname pakt-e2e --privileged --cgroupns=private \
        --tmpfs /run --tmpfs /run/lock --tmpfs /tmp:exec,mode=1777 -v "$name-docker:/var/lib/docker" \
        -v "$name-containerd:/var/lib/containerd" \
        --network "$2" "$SYSIMAGE" >/dev/null || return 1
    for _ in $(seq 1 60); do
        stand="$(docker exec "$name" systemctl is-system-running 2>/dev/null)"
        case "$stand" in running | degraded) break ;; esac
        sleep 1
    done
    case "$stand" in running | degraded) ;; *) echo "systemd does not start: ${stand:-?}" >&2; return 1 ;; esac
    docker cp "$T/pakt-installer.sh" "$name:/root/pakt-installer.sh" >/dev/null
}

# ---------------------------------------------------------------- Runs and checks
error=()
check() { local text="$1" aus; shift; aus="$("$@" 2>&1 >/dev/null)" || error+=("$text${aus:+ (${aus:0:300})}"); }
im() { local n="$1"; shift; docker exec "$n" "$@"; }

# without_ansi LOG: remove escape sequences and carriage returns (colours, spinner) so that the checks see plain text
without_ansi() { sed -i 's/\x1b\[[0-9;?]*[A-Za-z]//g; s/\r/\n/g' "$1"; }

# without_terminal NAME LOG [ENVIRONMENT…] -- OPTIONS…: loader without a terminal; exit status of the loader
without_terminal() {
    local name="$1" log="$2" env=() rc=0
    shift 2
    while [ $# -gt 0 ] && [ "$1" != -- ]; do env+=(-e "$1"); shift; done
    shift
    timeout 3600 docker exec -e LANG=C.UTF-8 -e TERM=xterm "${env[@]}" "$name" bash /root/pakt-installer.sh --lang de "$@" > "$log" 2>&1 || rc=$?
    without_ansi "$log"
    return "$rc"
}
# with_terminal NAME ANSWERS LOG: loader at a pseudo terminal (TERM=xterm: colours, progress bar, spinner), operated
# by expect in the test container (tools/installer-e2e/terminal.exp, answers and log under /root/e2e/, where
# no_secret checks them too); the (redacted) log is copied out afterwards. Exit status of the loader, 124 on timeout.
with_terminal() {
    local n="$1" rc=0
    im "$n" mkdir -p /root/e2e || return 1
    docker cp "$root/tools/installer-e2e/terminal.exp" "$n:/root/e2e/terminal.exp" >/dev/null || return 1
    docker cp "$2" "$n:/root/e2e/answers" >/dev/null || return 1
    timeout 3600 docker exec -e LANG=C.UTF-8 -e TERM=xterm "$n" expect -f /root/e2e/terminal.exp /root/e2e/answers /root/e2e/terminal.log \
        bash /root/pakt-installer.sh --lang de || rc=$?
    docker cp "$n:/root/e2e/terminal.log" "$3" >/dev/null || { echo "log missing" > "$3"; }
    without_ansi "$3"
    return "$rc"
}

# /health reports "fail" until the first backup has run (it starts right after the installation): wait up to 180 s
health_ok() { # NAME PORT
    local suffix="" answer=""
    [ "$2" = 443 ] || suffix=":$2"
    for _ in $(seq 1 60); do
        answer="$(im "$1" curl -sS --max-time 10 --resolve "$FQDN:$2:127.0.0.1" \
            --cacert /opt/pakt/pakt-root-ca.crt "https://$FQDN$suffix/health" 2>&1)"
        [[ "$answer" != *'"status":"ok"'* ]] || return 0
        sleep 3
    done
    echo "/health: $answer" >&2
    return 1
}
# A real secret age key (74 characters) in a file; the word alone also appears in the scripts
no_secret() {
    local hit
    hit="$(im "$1" sh -c 'grep -rlE "AGE-SECRET-KEY-1[0-9A-Z]{58}" /opt /root /tmp /var/log /var/lib/docker/containers 2>/dev/null')"
    [ -z "$hit" ] || { echo "found in: $hit" >&2; return 1; }
}
ufw_off() { im "$1" sh -c '! command -v ufw >/dev/null || LC_ALL=C ufw status | grep -q "Status: inactive"'; }
ufw_internet() {
    local s
    s="$(im "$1" sh -c 'LC_ALL=C ufw status')" || return 1
    grep -q "Status: active" <<< "$s" && grep -qE '^22/tcp +LIMIT' <<< "$s" && grep -qE '^80/tcp +ALLOW' <<< "$s" && grep -qE '^443/tcp +ALLOW' <<< "$s"
}
env_checksum() {
    im "$1" sh -c "grep -E '^(POSTGRES_PASSWORD|PAKT_OWNER_PASSWORD|PAKT_APP_PASSWORD|PAKT_HEALTH_TOKEN|BACKUP_AGE_RECIPIENT)=' /opt/pakt/deploy/.env | sha256sum"
}

run_ok() { [ "$1" = 0 ] || { error+=("Exit $1, log $2"); return 1; }; }

case_a() {
    local n="$P-a" log="$logs/a.log" rc=0
    system_start "$n" "$P-net" || { error+=("System does not start"); return; }
    # Port 443 taken beforehand: python3 -m http.server in the network of the test container (own container, system stays fresh)
    container+=("$P-a-port443")
    docker run -d --name "$P-a-port443" --network "container:$n" python:3-slim python -m http.server 443 >/dev/null
    for _ in $(seq 1 20); do [ -z "$(im "$n" ss -Htln 'sport = :443')" ] || break; sleep 0.5; done
    printf '%s\n' \
        $'Netzwerkumgebung.*: $\t1' \
        $'FQDN der Instanz.*FQDN: $\t'"$FQDN" \
        $'TLS-Zertifikat.*: $\t1' \
        $'HTTPS-Port.*443/tcp.*\\[8443\\]: $\t' \
        $'Backup-Verschlüsselung.*: $\t1' \
        $'Pakete jetzt aktualisieren.*: $\t' \
        $'Automatische Sicherheitsupdates.*: $\t' \
        $'Installation starten\\?.*: $\t' \
        $'letzten vier Zeichen.*: $\t@LETZTE4' > "$T/answers-a"
    with_terminal "$n" "$T/answers-a" "$log" || rc=$?
    run_ok "$rc" "$log" || return
    check "Output without unasked questions" sh -c "! grep -q 'unasked questions' '$log'"
    check "Preliminary check has checked Docker Hub" grep -q '✓ registry-1.docker.io' "$log"
    check "Key box was shown on the terminal" grep -qF 'AGE-SECRET-KEY-1[redacted]' "$log"
    check "Output contains the setup code" grep -Eq 'Einrichtungscode +[A-Za-z0-9]' "$log"
    check "/health over 8443 ok" health_ok "$n" 8443
    check "Port 8443 in .env" im "$n" grep -qx 'PAKT_HTTPS_PORT=8443' /opt/pakt/deploy/.env
    check "public age key in .env" im "$n" grep -qE '^BACKUP_AGE_RECIPIENT=age1[0-9a-z]{58}$' /opt/pakt/deploy/.env
    check "expect-Skript und -Protokoll liegen im System (von der Suche erfasst)" im "$n" test -s /root/e2e/terminal.log -a -s /root/e2e/terminal.exp
    check "secret key in no file" no_secret "$n"
    check "ufw still inactive" ufw_off "$n"
    check "keine unattended-upgrades ohne Zustimmung" im "$n" sh -c '! test -e /etc/apt/apt.conf.d/52pakt-unattended && ! grep -qs "^// Pakt:" /etc/apt/apt.conf.d/20auto-upgrades'
    check "keine Frage nach dem Neustart ohne Sicherheitsupdates" sh -c "! grep -q 'automatischem Reboot' '$log'"
}

case_b() {
    local n="$P-b" log="$logs/b.log" rc=0
    system_start "$n" "$P-net" || { error+=("System does not start"); return; }
    without_terminal "$n" "$log" -- --location internet --tls internal --domain "$FQDN" --backup-key "$AGEPUB" || rc=$?
    run_ok "$rc" "$log" || return
    check "Output contains the setup code" grep -Eq 'Einrichtungscode +[A-Za-z0-9]' "$log"
    check "Preliminary check has checked Docker Hub" grep -q '✓ registry-1.docker.io' "$log"
    check "/health over 443 ok" health_ok "$n" 443
    check "ufw aktiv mit 22/80/443" ufw_internet "$n"
    check "Sicherheitsupdates mit Neustart wie bisher" im "$n" grep -q 'Automatic-Reboot "true"' /etc/apt/apt.conf.d/52pakt-unattended
}

case_c() {
    local n="$P-a" log="$logs/c.log" rc=0 vorher nachher
    # Builds on (a): in the same system
    if ! docker container inspect "$n" >/dev/null 2>&1; then
        case_a
        [ "${#error[@]}" -eq 0 ] || { error=("Preparation (a): ${error[*]}"); return; }
    fi
    vorher="$(env_checksum "$n")"
    im "$n" sh -c 'cd /opt/pakt/deploy && docker compose down' >/dev/null 2>&1 || { error+=("docker compose down"); return; }
    im "$n" sh -c 'printf "\n%.0s" $(seq 1 30) > /root/answers'
    without_terminal "$n" "$log" PAKT_TTY=/root/answers -- || rc=$?
    run_ok "$rc" "$log" || return
    nachher="$(env_checksum "$n")"
    check "Passwords and keys in .env unchanged" test "$vorher" = "$nachher"
    check "existing key as default" grep -q 'Vorhandenen Public Key aus deploy/.env beibehalten' "$log"
    check "no new key generated" sh -c "! grep -q 'PRIVATER SCHLÜSSEL' '$log'"
    check "/health over 8443 ok" health_ok "$n" 8443
    check "secret key in no file" no_secret "$n"
}

direct_blocked() { ! im "$1" curl -sS --max-time 5 -o /dev/null https://registry-1.docker.io/; }

case_f() {
    local n="$P-f" log="$logs/f.log" rc=0 proxy="http://$P-squid:3128"
    system_start "$n" "$P-intern" || { error+=("System does not start"); return; }
    direct_blocked "$n" || { error+=("Direct access to the internet is not blocked"); return; }
    printf '%s\n' \
        $'HTTP\\(S\\)-Proxy \\(leer = direkt\\).*: $\t'"$proxy" \
        $'Netzwerkumgebung.*: $\t1' \
        $'FQDN der Instanz.*FQDN: $\t'"$FQDN" \
        $'TLS-Zertifikat.*: $\t1' \
        $'HTTPS-Port.*\\[443\\]: $\t' \
        $'Backup-Verschlüsselung.*: $\t2' \
        $'Public Key \\(age1…\\): $\t'"$AGEPUB" \
        $'Pakete jetzt aktualisieren.*: $\t' \
        $'Automatische Sicherheitsupdates.*: $\t' \
        $'Installation starten\\?.*: $\t' > "$T/answers-f"
    with_terminal "$n" "$T/answers-f" "$log" || rc=$?
    run_ok "$rc" "$log" || return
    check "Output without unasked questions" sh -c "! grep -q 'unasked questions' '$log'"
    check "Preliminary check has checked Docker Hub" grep -q '✓ registry-1.docker.io' "$log"
    check "/health over 443 ok" health_ok "$n" 443
    check "Proxy for apt entered" im "$n" grep -q "$proxy" /etc/apt/apt.conf.d/95pakt-proxy
    check "Proxy for the Docker daemon entered" im "$n" sh -c "tr '\\0' '\\n' < /proc/\$(pidof dockerd)/environ | grep -qx 'HTTPS_PROXY=$proxy'"
    check "Proxy for Pakt in .env" im "$n" grep -qx "PAKT_PROXY=$proxy" /opt/pakt/deploy/.env
    check "expect-Skript und -Protokoll liegen im System (von der Suche erfasst)" im "$n" test -s /root/e2e/terminal.log -a -s /root/e2e/terminal.exp
    check "secret key in no file" no_secret "$n"
    check "squid hat Docker Hub vermittelt" docker exec "$P-squid" grep -q 'CONNECT registry-1.docker.io:443' /var/log/squid/access.log
}

case_g() {
    local n="$P-g" log="$logs/g.log" rc=0
    system_start "$n" "$P-intern" || { error+=("System does not start"); return; }
    direct_blocked "$n" || { error+=("Direct access to the internet is not blocked"); return; }
    without_terminal "$n" "$log" -- --location intranet --tls internal --domain "$FQDN" --backup-key "$AGEPUB" || rc=$?
    check "Exit ≠ 0 (war $rc)" test "$rc" -ne 0
    check "Output lists registry-1.docker.io" grep -q 'registry-1.docker.io' "$log"
    check "Hint about approval or proxy" grep -q 'von Ihrer IT freigeben' "$log"
    check "Docker not installed" im "$n" sh -c '! command -v docker'
}

# ---------------------------------------------------------------- Main
release_folder
infrastruktur
result=() total=0
for f in "${cases[@]}"; do
    step "Case $f ($base)"
    error=()
    start=$SECONDS
    "case_$f"
    if [ "${#error[@]}" -eq 0 ]; then
        result+=("$f passed")
        echo "Case $f: passed ($((SECONDS - start)) s)"
    else
        result+=("$f failed")
        total=1
        echo "Case $f: failed ($((SECONDS - start)) s)"
        printf '  - %s\n' "${error[@]}"
    fi
done
echo
echo "Summary ($base): ${result[*]}"
echo "Logs: $logs"
exit "$total"
