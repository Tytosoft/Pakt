#!/usr/bin/env bash
# Tests for the installer scripts (deploy/installer-lib.sh and others). Runs without root.
# Usage: bash tools/installer-test.sh [SECTION…]   (sections: lib, compose, setup, age, network, loader; all if none given)
set -u
# Let each test select its character set with LANG, even in a UTF-8 CI environment.
unset LC_ALL LC_CTYPE
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
T="$(mktemp -d)"
SERVER_PID=
trap '[ -z "$SERVER_PID" ] || kill "$SERVER_PID" 2>/dev/null; rm -rf "$T"' EXIT
passed=0
failed=0

ok() { passed=$((passed + 1)); }
fail() { failed=$((failed + 1)); echo "ERROR: $*" >&2; }
# gleich NAME EXPECTED ACTUAL
gleich() { if [ "$2" = "$3" ]; then ok; else fail "$1: expected '$2', got '$3'"; fi; }
# succeeds NAME COMMAND… / fails NAME COMMAND… (output discarded)
succeeds() { local n="$1"; shift; if "$@" >/dev/null 2>&1; then ok; else fail "$n: should succeed: $*"; fi; }
fails() { local n="$1"; shift; if "$@" >/dev/null 2>&1; then fail "$n: should fail: $*"; else ok; fi; }

# Provide answers for questions (FD 3 reads from PAKT_TTY)
answers() { printf '%b' "$1" > "$T/tty"; export PAKT_TTY="$T/tty"; pi_tty_close; }

section_lib() {
    # shellcheck source=/dev/null
    . "$root/deploy/installer-lib.sh" || { echo "installer-lib.sh cannot be loaded" >&2; exit 1; }

    # Texts: the same keys in both languages
    local k
    for k in "${!PI_DE[@]}"; do if [ -n "${PI_EN[$k]+x}" ]; then ok; else fail "key $k missing in PI_EN"; fi; done
    for k in "${!PI_EN[@]}"; do if [ -n "${PI_DE[$k]+x}" ]; then ok; else fail "key $k missing in PI_DE"; fi; done
    if [ "${#PI_DE[@]}" -gt 0 ]; then ok; else fail "PI_DE empty"; fi

    # Default English; the locale (LANG) does not switch the language, only --lang or PAKT_LANG does
    ( unset PAKT_LANG; LANG=de_DE.UTF-8 pi_language; gleich "LANG de: English anyway" en "$PI_LANG" ) || fail "language LANG"
    ( unset PAKT_LANG; LANG=C pi_language; gleich "LANG C" en "$PI_LANG" ) || fail "language LANG C"
    PAKT_LANG=de pi_language; gleich "PAKT_LANG de" de "$PI_LANG"
    PAKT_LANG=fr pi_language; gleich "PAKT_LANG invalid: English" en "$PI_LANG"
    PAKT_LANG=de pi_language en; gleich "argument beats PAKT_LANG" en "$PI_LANG"
    gleich "default on loading: English" en "$(env -u PAKT_LANG LANG=de_DE.UTF-8 bash -c '. "$1"; echo "$PI_LANG"' _ "$root/deploy/installer-lib.sh")"
    pi_language de
    gleich "t de" "Netzwerkumgebung" "$(t title_environment)"
    gleich "t placeholder" "Port 443/tcp belegt durch nginx. Vorschlag:" "$(t port_busy 443 nginx)"
    pi_language en
    gleich "t en" "Network environment" "$(t title_environment)"
    gleich "t unknown" "gibt_es_not" "$(t gibt_es_not)"
    pi_language de

    # pi_ask
    export PAKT_TTY
    answers '\n'
    local v=""
    pi_ask v "Frage" "default" 2>/dev/null; gleich "question default" default "$v"
    answers 'x\n8443\n'
    pi_ask v "Port" 443 pi_port_ok 2>"$T/err"; gleich "question port" 8443 "$v"
    gleich "message once" 1 "$(grep -c 'Ungültiger Port' "$T/err")"
    answers ''
    ( pi_ask v "Frage" "x" ) >/dev/null 2>&1; gleich "question EOF" 130 $?
    answers 'ohne Zeilenende'
    pi_ask v "Frage" "x" 2>/dev/null; gleich "question last line without LF" "ohne Zeilenende" "$v"

    # pi_choice / pi_yes_no
    answers '2\n'
    pi_choice v "Wahl" intranet intranet internet 2>/dev/null; gleich "choice number" internet "$v"
    answers 'internet\n'
    pi_choice v "Wahl" intranet intranet internet 2>/dev/null; gleich "choice value" internet "$v"
    answers '\n'
    pi_choice v "Wahl" intranet intranet internet 2>/dev/null; gleich "choice default" intranet "$v"
    answers '7\n1\n'
    pi_choice v "Wahl" internet intranet internet 2>/dev/null; gleich "choice invalid then valid" intranet "$v"
    answers '\n'; pi_yes_no v "Q" j 2>/dev/null; gleich "yes_no default y" yes "$v"
    answers '\n'; pi_yes_no v "Q" n 2>/dev/null; gleich "yes_no default n" no "$v"
    answers 'nein\n'; pi_yes_no v "Q" j 2>/dev/null; gleich "yes_no no" no "$v"
    answers 'x\nJ\n'; pi_yes_no v "Q" n 2>/dev/null; gleich "yes_no Y" yes "$v"
    # [J/n] / [j/N] from the text table; English [Y/n] / [y/N], answer y/yes or Enter
    answers '\n'; pi_yes_no v "Q" j 2>"$T/err"; gleich "yes_no hint de y" 1 "$(grep -cF '[J/n]' "$T/err")"
    answers '\n'; pi_yes_no v "Q" n 2>"$T/err"; gleich "yes_no hint de n" 1 "$(grep -cF '[j/N]' "$T/err")"
    pi_language en
    answers '\n'; pi_yes_no v "Q" j 2>"$T/err"; gleich "yes_no en Enter" yes "$v"
    gleich "yes_no hint en y" 1 "$(grep -cF '[Y/n]' "$T/err")"
    gleich "yes_no en without Y/n" 0 "$(grep -cF '[J/n]' "$T/err")"
    answers 'yes\n'; pi_yes_no v "Q" n 2>"$T/err"; gleich "yes_no en yes" yes "$v"
    gleich "yes_no hint en n" 1 "$(grep -cF '[y/N]' "$T/err")"
    answers 'y\n'; pi_yes_no v "Q" n 2>/dev/null; gleich "yes_no en y" yes "$v"
    answers 'x\nno\n'; pi_yes_no v "Q" j 2>"$T/err"; gleich "yes_no en no" no "$v"
    gleich "yes_no en message" 1 "$(grep -c 'answer y or n' "$T/err")"
    pi_language de
    pi_tty_close

    # pi_interactive
    PAKT_TTY="$T/tty" succeeds "interactive with PAKT_TTY" pi_interactive
    if ( unset PAKT_TTY; pi_interactive </dev/null >/dev/null ) 2>/dev/null; then fail "interactive without terminal (output redirected)"; else ok; fi

    # Checks
    local n
    for n in pakt.corp.example a-b.c.example a.b; do succeeds "fqdn $n" pi_fqdn_ok "$n"; done
    for n in pakt 10.0.0.5 Pakt.Corp.Example -a.b "" a..b a.b- "pakt example.com"; do fails "fqdn '$n'" pi_fqdn_ok "$n"; done
    for n in 1 443 65535; do succeeds "port $n" pi_port_ok "$n"; done
    for n in 0 65536 x "" -1 08x; do fails "port '$n'" pi_port_ok "$n"; done
    local age
    age="age1$(printf 'q%.0s' $(seq 58))"
    succeeds "age ok" pi_age_ok "$age"
    fails "age too short" pi_age_ok "age1abc"
    fails "age secret" pi_age_ok "AGE-SECRET-KEY-1ABC"
    fails "age capital letters" pi_age_ok "age1$(printf 'Q%.0s' $(seq 58))"
    for n in http://proxy.corp.example:3128 https://p.example.com http://p.example.com/; do succeeds "proxy $n" pi_proxy_ok "$n"; done
    # shellcheck disable=SC2016
    for n in proxy:3128 "http://a b" "" http://p.example.com/path ftp://p.example.com 'http://a:b"c@p.example.com' 'http://a:b\c@p.example.com' 'http://a:b$c@p.example.com' 'http://a:p w@p.example.com' 'http://a:pw@x@p.example.com' "http://a:b'c@p.example.com"; do fails "proxy '$n'" pi_proxy_ok "$n"; done
    succeeds "proxy with credentials" pi_proxy_ok 'http://anna:p%40ss@proxy.corp.example:3128'
    gleich "error message without password for '" 0 "$(pi_proxy_ok "http://a:secret'x@p.example.com" 2>&1 | grep -c secret)"
    gleich "error message masks the password" 0 "$(pi_proxy_ok 'http://a:pw@x@p.example.com' 2>&1 | grep -c 'pw')"

    # PEM
    local d="$T/pem"; mkdir -p "$d"
    pem() { # pem NAME SAN
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=x \
            -addext "subjectAltName=DNS:$2" -keyout "$d/$1.key" -out "$d/$1.crt" 2>/dev/null
    }
    pem a pakt.corp.example; pem b pakt.corp.example; pem w '*.corp.example'
    succeeds "pem pair" pi_pem_pair_ok "$d/a.crt" "$d/a.key"
    fails "pem different key" pi_pem_pair_ok "$d/a.crt" "$d/b.key"
    fails "pem missing file" pi_pem_pair_ok "$d/nix.crt" "$d/a.key"
    echo "kein pem" > "$d/müll.crt"
    fails "pem no certificate" pi_pem_pair_ok "$d/müll.crt" "$d/a.key"
    openssl pkey -in "$d/a.key" -aes256 -passout pass:test -out "$d/enc.key" 2>/dev/null
    fails "pem encrypted key" timeout 10 bash -c '. "$1"; pi_pem_pair_ok "$2" "$3"' _ "$root/deploy/installer-lib.sh" "$d/a.crt" "$d/enc.key"
    pi_language de
    pi_pem_pair_ok "$d/a.crt" "$d/enc.key" 2>"$T/err" </dev/null
    gleich "pem encrypted message" 1 "$(grep -c 'verschlüsselt' "$T/err")"
    cat "$d/a.crt" "$d/b.crt" > "$d/kette.crt"
    succeeds "pem chain" pi_pem_pair_ok "$d/kette.crt" "$d/a.key"
    succeeds "pem name" pi_pem_name_ok "$d/a.crt" pakt.corp.example
    fails "pem wrong name" pi_pem_name_ok "$d/a.crt" other.corp.example
    succeeds "pem wildcard" pi_pem_name_ok "$d/w.crt" pakt.corp.example
    fails "pem wildcard other domain" pi_pem_name_ok "$d/w.crt" pakt.example.com
    fails "pem wildcard two levels" pi_pem_name_ok "$d/w.crt" a.pakt.corp.example

    # Ports
    export PI_SS=ss_test
    # shellcheck disable=SC2329
    ss_test() {
        case "${*: -1}" in
            "sport = :443" | "sport = :8443")
                echo 'LISTEN 0 511 0.0.0.0:'"${*: -1}"' 0.0.0.0:* users:(("nginx",pid=812,fd=6))' ;;
        esac
    }
    gleich "port_in_use name" nginx "$(pi_port_busy 443)"
    succeeds "port_in_use 443" pi_port_busy 443
    fails "port_in_use 9443 free" pi_port_busy 9443
    gleich "port_suggestion" 9443 "$(pi_port_suggestion)"
    unset PI_SS

    # .env
    local e="$T/env"
    printf 'A=1\nB=2\n' > "$e"
    pi_env_set "$e" A neu; gleich "env replaced" neu "$(pi_env_value "$e" A)"
    pi_env_set "$e" C 3; gleich "env appended" 3 "$(pi_env_value "$e" C)"
    pi_env_set "$e" U "https://x.example.com:8443/p|q&r\\s"; gleich "env special characters" 'https://x.example.com:8443/p|q&r\s' "$(pi_env_value "$e" U)"
    gleich "env lines" 4 "$(wc -l < "$e")"
    gleich "env B untouched" 2 "$(pi_env_value "$e" B)"
    gleich "env missing" "" "$(pi_env_value "$e" NIX)"
    # The value (proxy with password) appears in no argument list; the file permissions stay
    local av="$T/argv-lib" prog echt
    mkdir -p "$av"
    for prog in sed awk env grep cat mktemp mv chmod stat install dirname cp tee; do
        echt="$(type -P "$prog")" || continue
        # shellcheck disable=SC2016  # $* and $ARGV_LOG apply inside the stand-in script
        printf '#!/bin/bash\nprintf "%%s\\n" "%s $*" >> "$ARGV_LOG"\nexec %q "$@"\n' "$prog" "$echt" > "$av/$prog"
        chmod +x "$av/$prog"
    done
    printf 'A=1\nPAKT_PROXY=http://old.corp.example:3128\nB=2' > "$e"
    chmod 600 "$e"
    : > "$T/argv-lib.log"
    # shellcheck disable=SC2030,SC2031  # PATH deliberately applies to the subshell only
    (
        PATH="$av:$PATH"; hash -r; export ARGV_LOG="$T/argv-lib.log"
        pi_env_set "$e" PAKT_PROXY 'http://anna:secret@proxy.corp.example:3128'
        pi_env_set "$e" PAKT_NEU 'http://anna:geheim2@proxy.corp.example:3128'
    )
    gleich "env proxy replaced" 'http://anna:secret@proxy.corp.example:3128' "$(pi_env_value "$e" PAKT_PROXY)"
    gleich "env proxy appended" 'http://anna:geheim2@proxy.corp.example:3128' "$(pi_env_value "$e" PAKT_NEU)"
    gleich "env last line without LF stays" 2 "$(pi_env_value "$e" B)"
    gleich "env lines after replacing" 4 "$(wc -l < "$e")"
    gleich "env password in no argument list" 0 "$(grep -c secret "$T/argv-lib.log")"
    gleich "env permissions 0600 stay" 600 "$(stat -c %a "$e")"
    chmod 640 "$e"
    # shellcheck disable=SC2030,SC2031
    ( PATH="$av:$PATH"; hash -r; export ARGV_LOG="$T/argv-lib.log"; pi_env_set "$e" A 'zwei' )
    gleich "env permissions 0640 stay" 640 "$(stat -c %a "$e")"
    local rest=("$(dirname "$e")"/.env-neu.*)
    if [ -e "${rest[0]}" ]; then fail "env: intermediate file left over: ${rest[*]}"; else ok; fi
}

section_compose() {
    if ! command -v docker >/dev/null || ! command -v python3 >/dev/null; then fail "compose: docker and python3 needed"; return; fi
    local d="$T/compose"; mkdir -p "$d"
    # Old .env: only the values from .env.example, without the new lines
    {
        grep -v '^#' "$root/deploy/.env.example" | grep -Ev '^(POSTGRES_PASSWORD|PAKT_OWNER_PASSWORD|PAKT_APP_PASSWORD|BACKUP_AGE_RECIPIENT)=' | grep -Ev '^(PAKT_HTTPS_PORT|PAKT_HTTP_PUBLISH|PAKT_PORT_SUFFIX|PAKT_PROXY|PAKT_NO_PROXY|PAKT_SSL_CERT_FILE)='
        echo "POSTGRES_PASSWORD=testtesttesttesttesttest"
        echo "PAKT_OWNER_PASSWORD=testtesttesttesttesttest"
        echo "PAKT_APP_PASSWORD=testtesttesttesttesttest"
        echo "BACKUP_AGE_RECIPIENT=age1$(printf 'q%.0s' $(seq 58))"
    } > "$d/alt.env"
    cp "$d/alt.env" "$d/neu.env"
    printf 'PAKT_HTTPS_PORT=8443\nPAKT_HTTP_PUBLISH=127.0.0.1:0\nPAKT_PORT_SUFFIX=:8443\nPAKT_PROXY=http://proxy.corp.example:3128\n' >> "$d/neu.env"
    local evaluation='
import json, sys
c = json.load(sys.stdin)["services"]
def ports(s): return sorted("%s>%s" % (p.get("host_ip", "") + ":" + p["published"] if p.get("host_ip") else p["published"], p["target"]) for p in c[s]["ports"])
def tls(s): return sorted((v["target"], bool(v.get("read_only"))) for v in c[s]["volumes"] if v["source"].endswith("/tls"))
e = c["pakt"]["environment"]
print(" ".join(ports("caddy")))
print(e["PAKT_BASE_URL"])
print(e["SSL_CERT_FILE"])
print(e.get("HTTPS_PROXY", ""))
print(e.get("HTTP_PROXY", ""))
print(e["NO_PROXY"])
print(tls("caddy"), tls("pakt"))
'
    local a n
    a="$(docker compose -f "$root/deploy/compose.yaml" --env-file "$d/alt.env" config --format json 2>"$T/err" | python3 -I -c "$evaluation" 2>>"$T/err")" \
        || { fail "compose old: config fails: $(cat "$T/err")"; return; }
    gleich "old ports" "443>443 80>80" "$(sed -n 1p <<<"$a")"
    gleich "old BASE_URL" "https://pakt.example.com" "$(sed -n 2p <<<"$a")"
    gleich "old SSL_CERT_FILE" "/etc/ssl/certs/ca-certificates.crt" "$(sed -n 3p <<<"$a")"
    gleich "old HTTPS_PROXY empty" "" "$(sed -n 4p <<<"$a")"
    gleich "old HTTP_PROXY empty" "" "$(sed -n 5p <<<"$a")"
    gleich "old tls mounts read-only" "[('/tls', True)] [('/etc/pakt/tls', True)]" "$(sed -n 7p <<<"$a")"
    n="$(docker compose -f "$root/deploy/compose.yaml" --env-file "$d/neu.env" config --format json 2>"$T/err" | python3 -I -c "$evaluation" 2>>"$T/err")" \
        || { fail "compose new: config fails: $(cat "$T/err")"; return; }
    gleich "new ports" "127.0.0.1:0>80 8443>443" "$(sed -n 1p <<<"$n")"
    gleich "new BASE_URL" "https://pakt.example.com:8443" "$(sed -n 2p <<<"$n")"
    gleich "new HTTPS_PROXY" "http://proxy.corp.example:3128" "$(sed -n 4p <<<"$n")"
    gleich "new HTTP_PROXY" "http://proxy.corp.example:3128" "$(sed -n 5p <<<"$n")"
    case "$(sed -n 6p <<<"$n")" in db,*) ok ;; *) fail "new NO_PROXY does not contain db: $(sed -n 6p <<<"$n")" ;; esac
}

# ---------------------------------------------------------------- server-setup.sh
# Stand-in commands: log calls (except pure queries) to $MOCK_LOG.
# MOCK_BUSY="443:nginx 80:apache2" (ss), MOCK_COMPOSE=exit status of "docker compose version",
# MOCK_PS=output of "docker ps", MOCK_UFW=active|inactive (ufw status),
# MOCK_SSHD_T=output of "sshd -T" (printf %b, e.g. 'port 2222\n'),
# MOCK_PACKAGES=installed packages for dpkg-query (default docker-ce containerd.io), MOCK_UPGRADE_ERROR=1: "apt-get … upgrade" fails
mock_create() {
    local b="$1" n
    mkdir -p "$b"
    cat > "$b/mock" <<'EOF'
#!/usr/bin/env bash
n="$(basename "$0")"
case "$n" in
    ss)
        port="${*: -1}"; port="${port##*:}"
        for e in ${MOCK_BUSY:-}; do
            [ "${e%%:*}" = "$port" ] && echo "LISTEN 0 511 0.0.0.0:$port 0.0.0.0:* users:((\"${e#*:}\",pid=812,fd=6))"
        done
        exit 0 ;;
    dpkg) echo amd64; exit 0 ;;
    docker)
        case "$1 ${2:-}" in
            "compose version") exit "${MOCK_COMPOSE:-0}" ;;
            "compose pull"|"compose build"|"compose up")
                # See the environment Compose would have when reading compose.yaml (never needs the value itself in clear text)
                echo "environment $2: ${BACKUP_AGE_RECIPIENT:+set}" >> "${MOCK_LOG:-/dev/null}" ;;
            "ps "*) [ -z "${MOCK_PS:-}" ] || echo "$MOCK_PS"; exit 0 ;;
            "inspect "*) printf '%s\n' "${MOCK_INSPECT-/fremd no}"; exit 0 ;;
            "run "*)
                # age-keygen: only the call goes into the log, never the output (the secret key stays out)
                case "$*" in *cosign*)
                    echo "cosign-environment HTTPS_PROXY=${HTTPS_PROXY:-} HTTP_PROXY=${HTTP_PROXY:-} NO_PROXY=${NO_PROXY:-}" >> "${MOCK_LOG:-/dev/null}" ;;
                esac
                case "$*" in *age-keygen*)
                    echo "docker $*" >> "${MOCK_LOG:-/dev/null}"
                    echo "Public key: age1$(printf 'q%.0s' $(seq 58))" >&2
                    echo "# public key: age1$(printf 'q%.0s' $(seq 58))"
                    echo "AGE-SECRET-"KEY"-1$(printf 'Q%.0s' $(seq 54))ZX7K"
                    exit 0 ;;
                esac ;;
        esac ;;
    ufw) [ "${1:-}" != status ] || { echo "Status: ${MOCK_UFW:-inactive}"; exit 0; } ;;
    sshd) [ "${1:-}" != -T ] || { printf '%b' "${MOCK_SSHD_T:-}"; exit 0; } ;;
    swapon) [ "${1:-}" != --show ] || exit 0 ;;
    apt-mark) [ "${1:-}" != showhold ] || exit 0 ;;
    dpkg-query)
        for p in ${MOCK_PACKAGES-docker-ce containerd.io}; do [ "$p" != "${*: -1}" ] || { echo "install ok installed"; exit 0; }; done
        exit 1 ;;
esac
[ "$n" != apt-get ] || [ -z "${NEEDRESTART_MODE:-}" ] || n="NEEDRESTART_MODE=$NEEDRESTART_MODE $n"
[ -z "${PAKT_INSTALLER_PROXY:-}" ] || echo "LECK $n" >> "${MOCK_LOG:-/dev/null}"
echo "$n $*" >> "${MOCK_LOG:-/dev/null}"
[ -z "${MOCK_UPGRADE_ERROR:-}" ] || [ "${*: -1}" != upgrade ] || exit 100
exit 0
EOF
    chmod +x "$b/mock"
    # curl stand-in (PI_CURL): MOCK_CURL="TARGET:MODE=EXIT …" with TARGET = host[:port] or scheme://host[:port] and
    # MODE direkt|proxy|ca (ca = with --cacert); otherwise exit 0. Proxy like curl: http_proxy for http://, https_proxy for https://.
    # MOCK_CURL_LOG: "URL MODE" per call
    cat > "$b/curl-mock" <<'EOF'
#!/usr/bin/env bash
url="${*: -1}"
schema="${url%%://*}"
host="${url#*://}"; host="${host%%/*}"
mode=direkt
if [ "$schema" = https ]; then [ -z "${https_proxy:-}" ] || mode=proxy; else [ -z "${http_proxy:-}" ] || mode=proxy; fi
case "$*" in *--noproxy*) mode=direkt ;; esac
case "$*" in *--cacert*) mode=ca ;; esac
[ -z "${MOCK_CURL_LOG:-}" ] || echo "$url $mode" >> "$MOCK_CURL_LOG"
for e in ${MOCK_CURL:-}; do
    case "${e%=*}" in "$host:$mode" | "$schema://$host:$mode") exit "${e##*=}" ;; esac
done
exit 0
EOF
    chmod +x "$b/curl-mock"
    for n in ss dpkg dpkg-query apt-mark docker ufw apt-get systemctl timedatectl sshd fallocate mkswap swapon update-ca-certificates; do
        ln -sf mock "$b/$n"
    done
}

section_setup() {
    # shellcheck source=/dev/null
    . "$root/deploy/installer-lib.sh" || { echo "installer-lib.sh cannot be loaded" >&2; exit 1; }
    local e="$T/setup" age age2 k
    mkdir -p "$e"
    mock_create "$e/bin"
    printf 'ID=debian\nVERSION_ID="13"\nVERSION_CODENAME=trixie\nPRETTY_NAME="Debian GNU/Linux 13 (trixie)"\n' > "$e/os-release"
    age="age1$(printf 'q%.0s' $(seq 58))"
    age2="age1$(printf 'p%.0s' $(seq 58))"

    # Copy of the installation package (deploy/ only) below $1
    package() { rm -rf "$1"; mkdir -p "$1"; cp -a "$root/deploy" "$1/"; rm -f "$1/deploy/.env"; : > "$1/pakt-1.2.0-amd64.tar"; }
    # run ARG…: server-setup.sh from the copy $k; output in $e/out, $e/err, exit status in $rc
    # (environment: ANSWERS = input for the questions, empty = no terminal; MOCK_* as above; ROOT = PI_ROOT; LANGUAGE = PAKT_LANG (default de); WITHOUT_FARBE = NO_COLOR (default 1); TERMINAL = TERM (default xterm); LOCALE = LANG)
    run() {
        local tty=()
        : > "$e/log"
        if [ -n "${ANSWERS:-}" ]; then printf '%b' "$ANSWERS" > "$e/tty"; tty=(PAKT_TTY="$e/tty"); fi
        # Certificate store below PI_ROOT, otherwise the connectivity check is skipped
        [ -z "${ROOT:-}" ] || { mkdir -p "$ROOT/etc/ssl/certs"; : > "$ROOT/etc/ssl/certs/ca-certificates.crt"; }
        env -u https_proxy -u HTTPS_PROXY -u http_proxy -u HTTP_PROXY -u no_proxy -u NO_PROXY -u PAKT_TTY -u PI_ROOT -u PAKT_TEST_BIS -u PAKT_TTY_AUS PATH="$e/bin:$PATH" LANG="${LOCALE:-de_DE.UTF-8}" PAKT_LANG="${LANGUAGE-de}" NO_COLOR="${WITHOUT_FARBE-1}" TERM="${TERMINAL:-xterm}" \
            PAKT_OS_RELEASE="$e/os-release" PI_SS="$e/bin/ss" PI_DOCKER="$e/bin/docker" PI_CURL="$e/bin/curl-mock" MOCK_LOG="$e/log" \
            ${ROOT:+PI_ROOT="$ROOT"} ${ROOT:+PAKT_TEST_BIS=${TEST_UNTIL:-env}} ${TTY_OFF:+PAKT_TTY_AUS="$TTY_OFF"} "${tty[@]}" \
            bash "$k/deploy/server-setup.sh" "$@" >"$e/out" 2>"$e/err" </dev/null
        rc=$?
    }
    value() { sed -n "s/^$1=//p" "$e/out"; }
    # check NAME KEY=VALUE…: compare the dry-run output
    check() {
        local n="$1" pair; shift
        for pair in "$@"; do gleich "$n: ${pair%%=*}" "${pair#*=}" "$(value "${pair%%=*}")"; done
    }
    k="$e/package"; package "$k"
    local alt=(--domain pakt.example.com --backup-key "$age" --archive "$k/pakt-1.2.0-amd64.tar")
    local rc

    # Without a terminal, old options only: behaviour as before
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    gleich "old: exit" 0 "$rc"
    check "old" location=internet tls=letsencrypt domain=pakt.example.com port=443 http_publish=80 port_suffix= \
        updates=yes auto_updates=yes auto_restart=yes firewall=harden ssh=unchanged docker=present backup=given proxy= lang=de
    gleich "old: stdout only KEY=value" 0 "$(grep -cv '^[a-z_]*=' "$e/out")"
    gleich "old: nothing executed" "" "$(cat "$e/log")"
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --tls-internal
    check "tls-internal" tls=internal
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --no-firewall
    check "without-firewall" firewall=off
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --ssh-key "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample"
    check "ssh-key" ssh=key
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --proxy http://proxy.corp.example:3128
    check "proxy" proxy=http://proxy.corp.example:3128
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --unsinn
    gleich "unknown option: exit" 2 "$rc"
    # Invalid proxy address: message without the password
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --proxy 'http://anna:secret"x@proxy.corp.example:3128'
    gleich "invalid --proxy: exit" 2 "$rc"
    gleich "invalid --proxy: password masked" 0 "$(grep -c secret "$e/err")"
    if grep -q 'anna:\*\*\*@' "$e/err"; then ok; else fail "invalid --proxy: masked address missing: $(cat "$e/err")"; fi
    # --help names the option for automatic security updates
    ANSWERS='' run --help
    if grep -q -- '--auto-updates yes|no' "$e/out"; then ok; else fail "--help without --auto-updates"; fi

    # PAKT_INSTALLER_PROXY (from the loader): acts like --proxy, --proxy takes precedence, the variable is gone afterwards
    ANSWERS='' PAKT_INSTALLER_PROXY=http://user:secret@proxy.corp.example:3128 run --dry-run --source "$k" "${alt[@]}"
    check "loader proxy" proxy=http://user:***@proxy.corp.example:3128
    ANSWERS='' PAKT_INSTALLER_PROXY=http://user:secret@proxy.corp.example:3128 run --dry-run --source "$k" "${alt[@]}" --proxy http://other.corp.example:3128
    check "loader proxy: --proxy wins" proxy=http://other.corp.example:3128
    ANSWERS='' PAKT_INSTALLER_PROXY='http://a b' run --dry-run --source "$k" "${alt[@]}"
    if [ "$rc" -ne 0 ]; then ok; else fail "loader proxy invalid: exit 0"; fi

    # New options without a terminal
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --port 9443 --lang en
    check "company network switches" location=intranet tls=internal port=9443 http_publish=127.0.0.1:0 port_suffix=:9443 \
        updates=yes auto_updates=no auto_restart=no firewall=off lang=en
    # Automatic security updates on an internal network only with consent; the reboot requires them
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --auto-updates yes
    check "company network --auto-updates yes" updates=yes auto_updates=yes auto_restart=no
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --auto-restart yes
    check "company network --auto-restart yes" auto_updates=yes auto_restart=yes
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --auto-updates no --auto-restart yes
    if [ "$rc" -ne 0 ] && grep -q -- '--auto-updates' "$e/err"; then ok; else fail "--auto-updates no with --auto-restart yes: rc=$rc $(cat "$e/err")"; fi
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --auto-updates vielleicht
    gleich "--auto-updates maybe: exit" 2 "$rc"
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --updates yes
    check "company network --updates yes does not enable security updates" updates=yes auto_updates=no
    if grep -q '^  Wartung .*apt-get upgrade.*keine unattended-upgrades' "$e/err"; then ok; else fail "company network: maintenance without unattended-upgrades missing: $(grep Wartung "$e/err")"; fi
    # Internet as before: security updates when upgrading or rebooting
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --updates no
    check "internet --updates no" auto_updates=yes auto_restart=yes
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --auto-restart no
    check "internet --auto-restart no" auto_updates=yes auto_restart=no
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --auto-updates no
    check "internet --auto-updates no" auto_updates=no auto_restart=no
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location internet --port 8443
    gleich "internet with --port 8443: exit" 1 "$rc"
    MOCK_BUSY="443:nginx" ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    gleich "internet 443 in use: exit" 1 "$rc"
    gleich "internet 443 in use: names nginx" 1 "$(grep -c nginx "$e/err")"
    MOCK_BUSY="80:apache2" ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    check "80 in use" http_publish=127.0.0.1:0 port=443 port_suffix=
    if grep -q 'apache2' "$e/err" && grep -q 'Weiterleitung von HTTP auf HTTPS' "$e/err"; then ok; else fail "80 in use (internet): hint about the redirect missing: $(cat "$e/err")"; fi
    MOCK_BUSY="80:apache2" ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --lang en
    if grep -q 'redirected to HTTPS' "$e/err"; then ok; else fail "80 in use (internet, en): hint missing"; fi
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    gleich "80 free: no hint about the redirect" 0 "$(grep -c 'Weiterleitung' "$e/err")"
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --updates no --auto-restart no
    check "maintenance switches" updates=no auto_updates=no auto_restart=no
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --ssh-key "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample"
    gleich "company network with --ssh-key: exit" 1 "$rc"
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --tls bunt
    gleich "--tls colourful: exit" 2 "$rc"

    # Mandatory option missing without a terminal
    ANSWERS='' run --dry-run --source "$k" --backup-key "$age" --archive "$k/pakt-1.2.0-amd64.tar"
    if [ "$rc" -ne 0 ]; then ok; else fail "without --domain: exit 0"; fi
    gleich "without --domain: message" 1 "$(grep -c -- '--domain' "$e/err")"
    ANSWERS='' run --dry-run --source "$k" --domain pakt.example.com --archive "$k/pakt-1.2.0-amd64.tar"
    if [ "$rc" -ne 0 ]; then ok; else fail "without --backup-key: exit 0"; fi

    # Docker without Compose
    MOCK_COMPOSE=1 ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    if [ "$rc" -ne 0 ]; then ok; else fail "docker without compose: exit 0"; fi
    gleich "docker without compose: package named" 1 "$(grep -c 'docker-compose' "$e/err")"

    # No Docker on the system (real name "docker", without PI_DOCKER): the docker() function in the script does not count as Docker
    local no_restart="$e/no_restart-docker" d f
    mkdir -p "$no_restart"
    for f in "$e/bin"/*; do [ "$(basename "$f")" = docker ] || ln -sf "$f" "$no_restart/"; done
    for d in ${PATH//:/ }; do
        for f in "$d"/*; do
            [ "$(basename "$f")" != docker ] && [ -x "$f" ] && [ ! -e "$no_restart/$(basename "$f")" ] && ln -s "$f" "$no_restart/"
        done
    done
    env -u PI_DOCKER -u PAKT_TTY -u PI_ROOT -u https_proxy -u HTTPS_PROXY PATH="$no_restart" LANG=de_DE.UTF-8 PAKT_LANG=de NO_COLOR=1 PAKT_OS_RELEASE="$e/os-release" \
        PI_SS="$e/bin/ss" PI_CURL="$e/bin/curl-mock" bash "$k/deploy/server-setup.sh" --dry-run --source "$k" "${alt[@]}" \
        >"$e/out" 2>"$e/err" </dev/null
    gleich "without Docker: exit" 0 "$?"
    check "without Docker" docker=installieren

    # Questions, internal network, 443 taken by nginx
    local fragen='1\npakt.corp.example\n1\n\n1\n\n\n'
    MOCK_BUSY="443:nginx" ANSWERS="$fragen" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "questions: exit" 0 "$rc"
    check "questions" location=intranet tls=internal domain=pakt.corp.example port=8443 http_publish=127.0.0.1:0 port_suffix=:8443 \
        updates=yes auto_updates=no auto_restart=no firewall=off ssh=unchanged backup=generate
    if grep -q nginx "$e/err"; then ok; else fail "questions: stderr does not name nginx"; fi
    if grep -q 'Netzwerkumgebung' "$e/err"; then ok; else fail "questions: German question text missing"; fi
    if grep -q 'Pakt Installer 1.2.0' "$e/err" && grep -q 'Pakt 1.2.0 · Debian 13 (amd64)' "$e/err"; then ok; else fail "questions: header line missing: $(head -n 5 "$e/err")"; fi
    if grep -q '^  Wartung .*apt-get upgrade.*keine unattended-upgrades' "$e/err"; then ok; else fail "questions: maintenance line missing in the summary"; fi
    if grep -qF 'Automatische Sicherheitsupdates (unattended-upgrades, täglich)?   [j/N]' "$e/err"; then ok; else fail "questions: question about automatic security updates missing"; fi
    gleich "questions: without security updates no restart question" 0 "$(grep -c 'automatischem Reboot' "$e/err")"
    # Security updates accepted: only then the question about the reboot (default no)
    MOCK_BUSY="443:nginx" ANSWERS='1\npakt.corp.example\n1\n\n1\n\nj\n\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "questions security updates yes" auto_updates=yes auto_restart=no
    if grep -qF 'unattended-upgrades mit automatischem Reboot (04:30)?   [j/N]' "$e/err"; then ok; else fail "questions security updates yes: restart question missing"; fi
    if grep -q '^  Wartung .*unattended-upgrades ohne Reboot' "$e/err"; then ok; else fail "questions security updates yes: maintenance"; fi
    MOCK_BUSY="443:nginx" ANSWERS='1\npakt.corp.example\n1\n\n1\n\nj\nj\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "questions security updates and restart" auto_updates=yes auto_restart=yes
    # --auto-restart yes as an option: consent to security updates, neither question
    MOCK_BUSY="443:nginx" ANSWERS='1\npakt.corp.example\n1\n\n1\n\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar" --auto-restart yes
    check "questions --auto-restart yes" auto_updates=yes auto_restart=yes
    gleich "questions --auto-restart yes: no question about security updates" 0 "$(grep -c 'Automatische Sicherheitsupdates (' "$e/err")"
    gleich "questions: no SSH line on the internal network" 0 "$(grep -c '^  SSH ' "$e/err")"
    MOCK_UFW=active MOCK_BUSY="443:nginx" ANSWERS="$fragen" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "questions ufw active" firewall=add
    # invalid input is asked again; a port in use is rejected
    MOCK_BUSY="443:nginx 8443:nginx 9000:java" ANSWERS='3\n1\n10.0.0.5\npakt.corp.example\n1\n9000\n\n2\nage1kurz\n'"$age"'\nn\nj\nj\n' \
        run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "questions invalid" port=9443 backup=given updates=no auto_updates=yes auto_restart=yes
    # Internet: no TLS or port question, but the SSH key
    ANSWERS='2\npakt.example.com\n\n\n\nssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "questions internet" location=internet tls=letsencrypt port=443 updates=yes auto_updates=yes auto_restart=yes firewall=harden ssh=key backup=generate
    gleich "questions internet: no question of its own about security updates" 0 "$(grep -c 'Automatische Sicherheitsupdates (' "$e/err")"
    if grep -q '^  SSH .*nur Schlüssel, Passwort-Login aus' "$e/err"; then ok; else fail "questions internet: SSH line missing in the summary"; fi
    if grep -q '^  Wartung .*unattended-upgrades mit Reboot 04:30' "$e/err"; then ok; else fail "questions internet: maintenance line missing"; fi
    ANSWERS='2\npakt.example.com\n\nn\nn\n\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    if grep -q '^  SSH .*unverändert' "$e/err"; then ok; else fail "questions internet without key: SSH line"; fi
    if grep -q '^  Wartung .*kein upgrade.*keine unattended-upgrades' "$e/err"; then ok; else fail "questions internet: maintenance no/no"; fi
    # English
    ANSWERS="$fragen" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar" --lang en
    if grep -q 'Network environment' "$e/err"; then ok; else fail "English: question text missing"; fi
    check "English" lang=en
    if grep -qF 'Automatic security updates (unattended-upgrades, daily)?   [y/N]' "$e/err"; then ok; else fail "English: question about security updates missing"; fi
    if grep -qF 'Start installation?   [Y/n]' "$e/err" || grep -qF '[Y/n]' "$e/err"; then ok; else fail "English: [Y/n] missing"; fi
    gleich "English: no [J/n]" 0 "$(grep -cF -e '[J/n]' -e '[j/N]' "$e/err")"

    # Company certificate: a wrong key is rejected and asked again
    local d="$e/pem"; mkdir -p "$d"
    for n in a b; do
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=x \
            -addext "subjectAltName=DNS:pakt.corp.example" -keyout "$d/$n.key" -out "$d/$n.crt" 2>/dev/null
    done
    ANSWERS="1\npakt.corp.example\n2\n$d/a.crt\n$d/b.key\n$d/a.key\n\n1\n\n\n" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "company: exit" 0 "$rc"
    check "company" tls=custom port=443 http_publish=80 port_suffix=
    gleich "company: refusal" 1 "$(grep -c 'gehören nicht zusammen' "$e/err")"
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --tls custom --certificate "$d/a.crt" --cert-key "$d/b.key"
    gleich "company switch wrong key: exit" 1 "$rc"
    ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --location intranet --tls custom
    if [ "$rc" -ne 0 ]; then ok; else fail "company without files: exit 0"; fi

    # Real run up to .env (PI_ROOT, stand-in commands): internal network with company certificate
    local r="$e/root"
    rm -rf "$r"; mkdir -p "$r/opt"; package "$r/opt/pakt"; k="$r/opt/pakt"
    ROOT="$r" ANSWERS='' run --yes --location intranet --domain pakt.corp.example --backup-key "$age" --archive "$k/pakt-1.2.0-amd64.tar" \
        --tls custom --certificate "$d/a.crt" --cert-key "$d/a.key" --port 8443
    gleich "real company: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    local env="$k/deploy/.env"
    gleich "real company: PAKT_TLS" "tls /tls/pakt.crt /tls/pakt.key" "$(pi_env_value "$env" PAKT_TLS)"
    gleich "real company: PAKT_HTTPS_PORT" 8443 "$(pi_env_value "$env" PAKT_HTTPS_PORT)"
    gleich "real company: PAKT_HTTP_PUBLISH" 127.0.0.1:0 "$(pi_env_value "$env" PAKT_HTTP_PUBLISH)"
    gleich "real company: PAKT_PORT_SUFFIX" :8443 "$(pi_env_value "$env" PAKT_PORT_SUFFIX)"
    gleich "real company: domain" pakt.corp.example "$(pi_env_value "$env" PAKT_DOMAIN)"
    gleich "real company: key copied" 600 "$(stat -c %a "$k/deploy/tls/pakt.key" 2>/dev/null)"
    gleich "real company: certificate copied" 600 "$(stat -c %a "$k/deploy/tls/pakt.crt" 2>/dev/null)"
    gleich "real company: .env root only" 600 "$(stat -c %a "$env")"
    if [ -n "$(pi_env_value "$env" POSTGRES_PASSWORD)" ]; then ok; else fail "real company: password missing"; fi
    if grep -Eq '^(timedatectl|ufw --force|ufw (allow|limit|default))|fail2ban' "$e/log"; then fail "real company: system touched: $(cat "$e/log")"; else ok; fi
    if [ -e "$r/etc/ssh/sshd_config.d/10-pakt.conf" ]; then fail "real company: SSH touched"; else ok; fi
    # Without consent no automatic security updates on an internal network
    if [ -e "$r/etc/apt/apt.conf.d/52pakt-unattended" ] || [ -e "$r/etc/apt/apt.conf.d/20auto-upgrades" ]; then fail "real company: unattended-upgrades set up without consent"; else ok; fi
    if grep -q '^apt-get -y -q install .*unattended-upgrades' "$e/log"; then fail "real company: unattended-upgrades installed without consent"; else ok; fi
    gleich "real company: daemon.json created" 1 "$(grep -c max-size "$r/etc/docker/daemon.json" 2>/dev/null)"
    gleich "real company: PAKT_ORT" intranet "$(pi_env_value "$env" PAKT_ORT)"
    gleich "real company: nothing held without containers" 0 "$(grep -c '^apt-mark' "$e/log")"
    # Repetition: defaults from .env, passwords stay, only Enter keys
    local pw; pw="$(pi_env_value "$env" POSTGRES_PASSWORD)"
    pi_env_set "$env" PAKT_DOMAIN old.corp.example
    pi_env_set "$env" PAKT_HTTPS_PORT 9443
    pi_env_set "$env" PAKT_TLS "tls internal"
    pi_env_set "$env" BACKUP_AGE_RECIPIENT "$age2"
    ANSWERS='\n\n\n\n\n\n\n\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "repeat: exit" 0 "$rc"; [ "$rc" = 0 ] || tail -n 3 "$e/err" >&2
    check "repeat" domain=old.corp.example port=9443 tls=internal backup=present location=intranet
    # Repetition without a terminal: location from PAKT_ORT or derived from TLS/port, never silently "internet"
    ANSWERS='' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "repeat without terminal" location=intranet firewall=off auto_restart=no tls=internal domain=old.corp.example backup=present
    local location_line; location_line="$(grep '^PAKT_ORT=' "$env")"
    sed -i '/^PAKT_ORT=/d' "$env"
    pi_env_set "$env" PAKT_HTTPS_PORT 443
    ANSWERS='' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "derived from tls internal" location=intranet firewall=off auto_restart=no tls=internal port=443
    sed -i 's/^PAKT_TLS=.*/# PAKT_TLS=/' "$env"
    pi_env_set "$env" PAKT_HTTPS_PORT 9443
    ANSWERS='' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "derived from port" location=intranet port=9443
    pi_env_set "$env" PAKT_HTTPS_PORT 443
    ANSWERS='' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "derived: old .env public" location=internet tls=letsencrypt firewall=harden
    printf '%s\n' "$location_line" >> "$env"
    pi_env_set "$env" PAKT_HTTPS_PORT 9443
    pi_env_set "$env" PAKT_TLS "tls internal"
    rm -f "$r/etc/docker/daemon.json"
    MOCK_UFW=active MOCK_PS=abc ROOT="$r" ANSWERS='\n\n\n\n\n\n\n\n' run --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "real repeat: exit" 0 "$rc"
    gleich "real repeat: password stays" "$pw" "$(pi_env_value "$env" POSTGRES_PASSWORD)"
    gleich "real repeat: key stays" "$age2" "$(pi_env_value "$env" BACKUP_AGE_RECIPIENT)"
    gleich "real repeat: port" 9443 "$(pi_env_value "$env" PAKT_HTTPS_PORT)"
    gleich "real repeat: TLS" "tls internal" "$(pi_env_value "$env" PAKT_TLS)"
    gleich "real repeat: ufw extended" "ufw allow 9443/tcp" "$(grep '^ufw ' "$e/log")"
    if grep -q 'systemctl restart docker' "$e/log"; then fail "real repeat: Docker restarted despite running containers"; else ok; fi
    if [ -e "$r/etc/docker/daemon.json" ]; then fail "real repeat: daemon.json created despite running containers"; else ok; fi
    # Other containers running: Docker packages held during the upgrade, released again afterwards
    local z_hold z_upgrade z_unhold
    z_hold="$(grep -n '^apt-mark hold docker-ce containerd.io$' "$e/log" | cut -d: -f1)"
    z_upgrade="$(grep -n '^NEEDRESTART_MODE=l apt-get -y -q -o Dpkg::Options::=--force-confold upgrade$' "$e/log" | cut -d: -f1)"
    z_unhold="$(grep -n '^apt-mark unhold docker-ce containerd.io$' "$e/log" | cut -d: -f1)"
    if [ -n "$z_hold" ] && [ -n "$z_upgrade" ] && [ -n "$z_unhold" ] && [ "$z_hold" -lt "$z_upgrade" ] && [ "$z_upgrade" -lt "$z_unhold" ]; then ok
    else fail "real repeat: hold/upgrade/unhold missing or wrong order: $(cat "$e/log")"; fi
    if grep -q 'Docker-Pakete' "$e/out"; then ok; else fail "real repeat: hint about held Docker packages missing"; fi
    MOCK_UPGRADE_ERROR=1 MOCK_PS=abc ROOT="$r" ANSWERS='' run --archive "$k/pakt-1.2.0-amd64.tar"
    if [ "$rc" -ne 0 ]; then ok; else fail "upgrade fails: exit 0"; fi
    gleich "upgrade fails: released again" "apt-mark unhold docker-ce containerd.io" "$(tail -n 1 "$e/log")"

    # Abort at the confirmation or with Ctrl+D: nothing changed
    rm -f "$env"
    ROOT="$r" ANSWERS='1\npakt.corp.example\n' run --archive "$k/pakt-1.2.0-amd64.tar" --backup-key "$age"
    gleich "Ctrl+D: exit" 130 "$rc"
    if [ -e "$env" ]; then fail "Ctrl+D: .env created"; else ok; fi
    ROOT="$r" ANSWERS='1\npakt.corp.example\n1\n\n\n\nn\n' run --archive "$k/pakt-1.2.0-amd64.tar" --backup-key "$age"
    gleich "start n: exit" 0 "$rc"
    if [ -e "$env" ]; then fail "start n: .env created"; else ok; fi
    gleich "start n: nothing executed" "" "$(cat "$e/log")"
    if grep -q 'Zusammenfassung' "$e/err"; then ok; else fail "start n: summary missing"; fi
    ROOT="$r" ANSWERS='1\npakt.corp.example\n1\n\n\n\n' run --archive "$k/pakt-1.2.0-amd64.tar" --backup-key "$age" --yes
    gleich "--yes: exit" 0 "$rc"
    if [ -e "$env" ]; then ok; else fail "--yes: no .env"; fi

    # Real run, internet, old options: hardening as before
    rm -rf "$r"; mkdir -p "$r/opt"; package "$r/opt/pakt"
    MOCK_PS=abc ROOT="$r" ANSWERS='' run --domain pakt.example.com --backup-key "$age" --archive "$k/pakt-1.2.0-amd64.tar" --ssh-key "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIExample"
    gleich "real internet: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    gleich "real internet: PAKT_HTTPS_PORT" 443 "$(pi_env_value "$env" PAKT_HTTPS_PORT)"
    gleich "real internet: PAKT_HTTP_PUBLISH" 80 "$(pi_env_value "$env" PAKT_HTTP_PUBLISH)"
    gleich "real internet: PAKT_PORT_SUFFIX" "" "$(pi_env_value "$env" PAKT_PORT_SUFFIX)"
    gleich "real internet: PAKT_TLS commented out" 0 "$(grep -c '^PAKT_TLS=' "$env")"
    # Firewall: only add rules, never reset; SSH on the default port when sshd -T reports nothing.
    gleich "real internet: firewall not reset" 0 "$(grep -c '^ufw --force reset' "$e/log")"
    if grep -qx 'ufw limit 22/tcp' "$e/log"; then ok; else fail "real internet: SSH port 22 not opened"; fi
    if grep -qx 'ufw allow 443/tcp' "$e/log" && grep -qx 'ufw --force enable' "$e/log"; then ok; else fail "real internet: firewall incomplete"; fi
    if grep -q '^timedatectl set-timezone' "$e/log"; then ok; else fail "real internet: time zone not set"; fi
    if grep -q 'fail2ban' "$e/log"; then ok; else fail "real internet: fail2ban missing"; fi
    if grep -q '^apt-get -y -q -o Dpkg::Options::=--force-confold upgrade' "$e/log"; then ok; else fail "real internet: no upgrade"; fi
    gleich "real internet: restart" 'Unattended-Upgrade::Automatic-Reboot "true";' \
        "$(grep 'Automatic-Reboot "' "$r/etc/apt/apt.conf.d/52pakt-unattended" 2>/dev/null)"
    gleich "real internet: Remove-Unused-Dependencies" 1 "$(grep -c 'Remove-Unused-Dependencies "true"' "$r/etc/apt/apt.conf.d/52pakt-unattended" 2>/dev/null)"
    gleich "real internet: 20auto-upgrades with Pakt marker" 1 "$(grep -c '^// Pakt:' "$r/etc/apt/apt.conf.d/20auto-upgrades" 2>/dev/null)"
    if grep -q '^apt-get -y -q install .*unattended-upgrades' "$e/log"; then ok; else fail "real internet: unattended-upgrades not installed"; fi
    if [ -f "$r/etc/ssh/sshd_config.d/10-pakt.conf" ]; then ok; else fail "real internet: SSH not hardened"; fi
    if grep -q '^docker load' "$e/log"; then fail "real internet: ran beyond .env"; else ok; fi
    gleich "real internet: PAKT_ORT" internet "$(pi_env_value "$env" PAKT_ORT)"
    gleich "real internet: nothing held" 0 "$(grep -c '^apt-mark' "$e/log")"
    # Repetition with a terminal, only Enter keys: stays public
    ANSWERS='\n\n\n\n\n\n\n' run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    check "repeat internet with terminal" location=internet tls=letsencrypt firewall=harden domain=pakt.example.com backup=present
    # Custom SSH port (from sshd -T): this port is allowed, 22 is not added, nothing is reset
    rm -rf "$r"; mkdir -p "$r/opt"; package "$r/opt/pakt"
    MOCK_SSHD_T='port 2222\nlistenaddress [::]:2222\nlistenaddress 0.0.0.0:2222\n' MOCK_PS=abc ROOT="$r" ANSWERS='' \
        run --domain pakt.example.com --backup-key "$age" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "own SSH port: exit" 0 "$rc"
    gleich "own SSH port: rules" "ufw limit 2222/tcp" "$(grep '^ufw limit' "$e/log")"
    gleich "own SSH port: no reset" 0 "$(grep -c '^ufw --force reset' "$e/log")"

    # Internal network with consent: security updates without automatic removal of packages; "nein" only removes the
    # files Pakt created itself
    local uu="$r/etc/apt/apt.conf.d" uu_custom=(--yes --location intranet --tls internal --port 8443 --domain pakt.corp.example --backup-key "$age" --archive "$k/pakt-1.2.0-amd64.tar")
    rm -rf "$r"; mkdir -p "$r/opt"; package "$r/opt/pakt"
    MOCK_PS='' ROOT="$r" ANSWERS='' run "${uu_custom[@]}" --auto-updates yes
    gleich "company security updates: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    gleich "company security updates: without restart" 'Unattended-Upgrade::Automatic-Reboot "false";' "$(grep 'Automatic-Reboot "' "$uu/52pakt-unattended" 2>/dev/null)"
    gleich "company security updates: no Remove-Unused-Dependencies" 0 "$(grep -c 'Remove-Unused' "$uu/52pakt-unattended" 2>/dev/null)"
    gleich "company security updates: daily" 1 "$(grep -c 'Unattended-Upgrade "1"' "$uu/20auto-upgrades" 2>/dev/null)"
    gleich "company security updates: Pakt marker" 1 "$(grep -c '^// Pakt:' "$uu/20auto-upgrades" 2>/dev/null)"
    if grep -q '^apt-get -y -q install .*unattended-upgrades' "$e/log"; then ok; else fail "company security updates: package not installed"; fi
    MOCK_PS='' ROOT="$r" ANSWERS='' run "${uu_custom[@]}" --auto-updates no
    gleich "company security updates no: exit" 0 "$rc"
    if [ -e "$uu/52pakt-unattended" ] || [ -e "$uu/20auto-upgrades" ]; then fail "company security updates no: own files not removed"; else ok; fi
    # A foreign 20auto-upgrades (e.g. from Ubuntu) stays
    printf 'APT::Periodic::Update-Package-Lists "1";\nAPT::Periodic::Unattended-Upgrade "1";\n' > "$uu/20auto-upgrades"
    MOCK_PS='' ROOT="$r" ANSWERS='' run "${uu_custom[@]}"
    gleich "company foreign 20auto-upgrades: exit" 0 "$rc"
    gleich "company foreign 20auto-upgrades stays" 'APT::Periodic::Unattended-Upgrade "1";' "$(grep 'Unattended-Upgrade' "$uu/20auto-upgrades" 2>/dev/null)"

    # Loader's download folder: gone after a successful run, but only the known files
    local dlb="$e/dlb" rr="$e/root-clean_up"
    ak() { rm -rf "$dlb" "$rr"; mkdir -p "$dlb/1.2.0" "$rr/opt"; package "$rr/opt/pakt"; rm -f "$rr/opt/pakt/deploy/cosign.pub"
        for f in pakt-deploy-1.2.0.zip pakt-deploy-1.2.0.zip.sig pakt-1.2.0-amd64.tar pakt-1.2.0-amd64.tar.sig; do : > "$dlb/1.2.0/$f"; done; }
    clean_up_run() { # CALLER ENVIRONMENT…
        ROOT="$rr" TEST_UNTIL=end MOCK_PS="${PS_VALUE-abc}" ANSWERS='' run --yes --location internet --updates no --auto-restart no --no-firewall \
            --domain pakt.example.com --backup-key "$age" --source "$rr/opt/pakt" --archive "$dlb/1.2.0/pakt-1.2.0-amd64.tar"
    }
    k="$e/package"; package "$k"
    ak; PAKT_DOWNLOAD_DIR="$dlb" clean_up_run
    gleich "cleanup: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    if [ ! -e "$dlb" ]; then ok; else fail "cleanup: download folder still there: $(ls -R "$dlb")"; fi
    ak; : > "$dlb/1.2.0/eigene-file.txt"; PAKT_DOWNLOAD_DIR="$dlb" clean_up_run
    if [ -f "$dlb/1.2.0/eigene-file.txt" ] && [ ! -e "$dlb/1.2.0/pakt-1.2.0-amd64.tar" ]; then ok; else fail "cleanup: foreign file not preserved or archive still there"; fi
    ak; clean_up_run
    if [ -f "$dlb/1.2.0/pakt-1.2.0-amd64.tar" ]; then ok; else fail "cleanup without PAKT_DOWNLOAD_DIR: files deleted"; fi
    # Archive not below PAKT_DOWNLOAD_DIR: delete nothing
    ak; PAKT_DOWNLOAD_DIR="$e/anderswo" clean_up_run
    if [ -f "$dlb/1.2.0/pakt-1.2.0-amd64.tar" ]; then ok; else fail "cleanup: foreign folder touched"; fi
    # PAKT_INSTALLER_PROXY does not reach child processes (docker, apt …)
    ak; PS_VALUE='' PAKT_INSTALLER_PROXY=http://user:secret@proxy.corp.example:3128 clean_up_run
    if [ -s "$e/log" ] && ! grep -q '^LECK' "$e/log"; then ok; else fail "PAKT_INSTALLER_PROXY inherited by child processes or nothing ran: rc=$rc $(head -5 "$e/log") $(tail -3 "$e/err")"; fi
    # Abort: delete nothing
    ak; PAKT_DOWNLOAD_DIR="$dlb" MOCK_PS='' ROOT="$rr" TEST_UNTIL=end ANSWERS='' run --yes --location intranet --tls internal --port 8443 --domain pakt.corp.example --source "$rr/opt/pakt" --archive "$dlb/1.2.0/pakt-1.2.0-amd64.tar"
    if [ "$rc" -ne 0 ] && [ -f "$dlb/1.2.0/pakt-1.2.0-amd64.tar" ]; then ok; else fail "cleanup on abort: rc=$rc"; fi

    # ---- Output modes and language (the helpers above run with NO_COLOR=1 and PAKT_LANG=de)
    # esc FILE: number of lines with escape sequences
    esc() { grep -c $'\e' "$1"; }
    # Not a terminal: plain one-line steps, no escape sequences, even with TERM=xterm and without NO_COLOR
    WITHOUT_FARBE='' ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    gleich "plain: exit" 0 "$rc"
    gleich "plain: no escape sequences" 0 "$(esc "$e/err")"
    gleich "plain: step as one line" 1 "$(grep -cx '\[1/8\] Konfiguration' "$e/err")"
    gleich "plain: no bar" 0 "$(grep -c '░' "$e/err")"
    gleich "plain: stdout only KEY=value" 0 "$(grep -cv '^[a-z_]*=' "$e/out")"
    # PAKT_TTY forces terminal output: colours and the progress bar
    WITHOUT_FARBE='' ANSWERS="$fragen" MOCK_BUSY="443:nginx" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "fancy: exit" 0 "$rc"
    if [ "$(esc "$e/err")" -gt 0 ]; then ok; else fail "fancy: no colours"; fi
    if grep -q '\[1/8\].*Konfiguration.*░░░░.*  0%' "$e/err"; then ok; else fail "fancy: progress line missing: $(grep '1/8' "$e/err")"; fi
    if grep -q 'Netzwerkumgebung' "$e/err"; then ok; else fail "fancy: question missing"; fi
    # Prompts end in plain ": " (no escape sequence after them; expect patterns and readability rely on it)
    gleich "fancy: prompt without escape after it" 0 "$(grep -cE $': \e\\[[0-9;]*m *$' "$e/err")"
    if grep -qF '[J/n]: ' "$e/err"; then ok; else fail "fancy: yes/no question missing"; fi
    gleich "fancy: stdout without escape (dry run)" 0 "$(esc "$e/out")"
    # NO_COLOR, TERM=dumb and --yes switch the terminal output off again
    ANSWERS="$fragen" MOCK_BUSY="443:nginx" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "NO_COLOR: no escape sequences" 0 "$(esc "$e/err")"
    gleich "NO_COLOR: step as one line" 1 "$(grep -cx '\[1/8\] Konfiguration' "$e/err")"
    WITHOUT_FARBE='' TERMINAL=dumb ANSWERS="$fragen" MOCK_BUSY="443:nginx" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "TERM=dumb: no escape sequences" 0 "$(esc "$e/err")"
    WITHOUT_FARBE='' ANSWERS="$fragen" run --dry-run --source "$k" "${alt[@]}" --yes
    gleich "--yes: exit" 0 "$rc"
    gleich "--yes: no escape sequences" 0 "$(esc "$e/err")"
    # ASCII fallback without a UTF-8 locale
    LOCALE=C WITHOUT_FARBE='' ANSWERS="$fragen" MOCK_BUSY="443:nginx" run --dry-run --source "$k" --archive "$k/pakt-1.2.0-amd64.tar"
    gleich "ASCII: no Unicode bar" 0 "$(grep -c -e '░' -e '█' -e '✓' -e '▸' "$e/err")"
    if grep -q '\[1/8\].*\.\.\.\..*  0%' "$e/err"; then ok; else fail "ASCII: bar missing: $(grep '1/8' "$e/err")"; fi
    # Language: English by default (LANG=de_DE.UTF-8 does not matter), German with --lang de or PAKT_LANG=de
    LANGUAGE='' ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    check "default language" lang=en
    if grep -qx '\[1/8\] Configuration' "$e/err" && grep -q 'Summary' "$e/err"; then ok; else fail "default language: English texts missing: $(head -n 5 "$e/err")"; fi
    LANGUAGE='' ANSWERS='' run --dry-run --source "$k" "${alt[@]}" --lang de
    check "--lang de" lang=de
    if grep -q 'Zusammenfassung' "$e/err"; then ok; else fail "--lang de: German texts missing"; fi
    ANSWERS='' run --help
    if grep -q -- '--lang en|de' "$e/out" && grep -q 'PAKT_LANG=de' "$e/out" && grep -q -- '--yes' "$e/out"; then ok; else fail "--help: language/--yes not described"; fi
    # Step counter after the loader: continues at PAKT_PROGRESS_OFFSET, no second header
    PAKT_PROGRESS_OFFSET=5 ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    gleich "offset: step 6/13" 1 "$(grep -cx '\[6/13\] Konfiguration' "$e/err")"
    gleich "offset: no second header" 0 "$(grep -c 'Pakt Installer' "$e/err")"
    gleich "offset: system line" 1 "$(grep -c 'Pakt 1.2.0 · Debian 13' "$e/err")"
    PAKT_PROGRESS_OFFSET='x;1' ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    gleich "offset invalid: from 1" 1 "$(grep -cx '\[1/8\] Konfiguration' "$e/err")"
    # Firewall summary: hardening keeps existing rules (no reset) and names the SSH ports
    MOCK_SSHD_T='port 2222\n' ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    if grep -q '^  Firewall .*SSH (2222), 80, 443.*Regeln bleiben' "$e/err"; then ok; else fail "firewall summary: $(grep Firewall "$e/err")"; fi
    gleich "firewall summary: nothing about resetting" 0 "$(grep -ci 'zurücksetz' "$e/err")"
    LANGUAGE='' MOCK_SSHD_T='port 2222\n' ANSWERS='' run --dry-run --source "$k" "${alt[@]}"
    if grep -q '^  Firewall .*allow SSH (2222), 80, 443; rules kept' "$e/err"; then ok; else fail "firewall summary en: $(grep Firewall "$e/err")"; fi
    # Full run in both modes (to the end, with stand-in commands)
    ak; PAKT_DOWNLOAD_DIR="$dlb" ROOT="$rr" TEST_UNTIL=end MOCK_PS=abc WITHOUT_FARBE='' ANSWERS='\n\n' run --location internet --updates no \
        --auto-restart no --no-firewall --domain pakt.example.com --backup-key "$age" --source "$rr/opt/pakt" --archive "$dlb/1.2.0/pakt-1.2.0-amd64.tar"
    gleich "fancy full: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    local s
    for s in 2 3 4 5 6 7 8; do if grep -q "\[$s/8\]" "$e/err"; then ok; else fail "fancy full: step $s/8 missing"; fi; done
    if grep -q '100%' "$e/err"; then ok; else fail "fancy full: 100 % missing"; fi
    if grep -q 'Pakt ist bereit' "$e/out" && grep -q 'https://pakt.example.com' "$e/out" && grep -q 'Nächste Schritte' "$e/out"; then ok; else fail "fancy full: closing box missing: $(cat "$e/out")"; fi
    gleich "fancy full: installer log 0600" 600 "$(stat -c %a "$rr/var/log/pakt-installer.log" 2>/dev/null)"
    if grep -q -- '---- Paketlisten aktualisieren' "$rr/var/log/pakt-installer.log" 2>/dev/null; then ok; else fail "fancy full: commands not in the log"; fi
    if grep -q "Installer-Log.*$rr/var/log/pakt-installer.log" "$e/out"; then ok; else fail "fancy full: log in the box missing"; fi
    ak; rm -rf "$rr/var/log"; ANSWERS='' clean_up_run
    gleich "plain full: exit" 0 "$rc"
    gleich "plain full: no escape sequences" 0 "$(cat "$e/out" "$e/err" | grep -c $'\e')"
    if grep -q 'Pakt ist bereit' "$e/out" && grep -q '^  · Paketlisten aktualisieren' "$e/err"; then ok; else fail "plain full: box or command line missing"; fi
    if [ -e "$rr/var/log/pakt-installer.log" ]; then fail "plain full: installer log created (output should stay inline)"; else ok; fi
}

section_age() {
    # shellcheck source=/dev/null
    . "$root/deploy/installer-lib.sh" || { echo "installer-lib.sh cannot be loaded" >&2; exit 1; }
    local a="$T/age" aus pub secret rc
    mkdir -p "$a/bin"
    mock_create "$a/bin"
    pub="age1$(printf 'q%.0s' $(seq 58))"
    secret="AGE-SECRET-KEY-1$(printf 'Q%.0s' $(seq 54))ZX7K"
    pi_language de
    export PI_DOCKER="$a/bin/docker"
    # Output of the box into a file outside $T (the key must not end up there)
    aus="$(mktemp -d)"
    export PAKT_TTY_AUS="$aus/aus" PI_ROOT="$T/age/root" MOCK_LOG="$a/log"
    : > "$a/log"

    pi_age_generate pakt-backup:1.2.0
    gleich "generate: public" "$pub" "${PI_AGE_PUBLIC:-}"
    gleich "generate: secret" "$secret" "${PI_AGE_SECRET:-}"
    if grep -q 'age-keygen' "$a/log"; then ok; else fail "generate: call not logged"; fi
    if grep -q -- '--log-driver none' "$a/log"; then ok; else fail "generate: --log-driver none missing"; fi
    gleich "generate: key not in the log" 0 "$(grep -cE 'AGE-SECRET-KEY-1[0-9A-Z]' "$a/log")"
    ( PI_DOCKER=/nicht/present; pi_age_generate x ) 2>/dev/null; gleich "generate: Docker missing" 1 $?

    answers 'FALSCH\nZX7K\n'
    pi_age_show_and_confirm 2>"$a/err"; rc=$?
    gleich "confirm: success after second attempt" 0 "$rc"
    gleich "confirm: key deleted" "" "${PI_AGE_SECRET:-}"
    if grep -q "$secret" "$aus/aus"; then ok; else fail "confirm: box does not show the key"; fi
    if grep -q "Passwortmanager" "$aus/aus"; then ok; else fail "confirm: hint missing"; fi
    gleich "confirm: key not on stderr" 0 "$(grep -c AGE-SECRET-KEY "$a/err")"
    # three wrong attempts: the box appears again
    pi_age_generate pakt-backup:1.2.0
    answers 'a\nb\nc\nZX7K\n'
    : > "$aus/aus"
    pi_age_show_and_confirm 2>/dev/null; rc=$?
    gleich "confirm: success after three failed attempts" 0 "$rc"
    gleich "confirm: box twice" 2 "$(grep -c "$secret" "$aus/aus")"
    # PAKT_TTY_AUS without PI_ROOT (real environment) is ignored
    pi_age_generate pakt-backup:1.2.0
    answers 'ZX7K\n'
    rm -f "$aus/aus"
    ( unset PI_ROOT; pi_age_show_and_confirm ) >/dev/null 2>&1
    if [ -e "$aus/aus" ]; then fail "PAKT_TTY_AUS without PI_ROOT: file created"; else ok; fi
    # Ctrl+D aborts
    pi_age_generate pakt-backup:1.2.0
    answers ''
    ( pi_age_show_and_confirm ) >/dev/null 2>&1; gleich "confirm: EOF" 130 $?
    unset PI_AGE_SECRET

    # server-setup.sh
    local e="$T/setup" k="$T/setup/package" r="$T/setup/root" env
    mkdir -p "$e"
    mock_create "$e/bin"
    printf 'ID=debian\nVERSION_ID="13"\nVERSION_CODENAME=trixie\nPRETTY_NAME="Debian GNU/Linux 13 (trixie)"\n' > "$e/os-release"
    rm -rf "$k"; mkdir -p "$k"; cp -a "$root/deploy" "$k/"; rm -f "$k/deploy/.env"; : > "$k/pakt-1.2.0-amd64.tar"
    # Sign the archive with a throwaway key (the check really runs)
    openssl ecparam -name prime256v1 -genkey -noout -out "$e/sig.key" 2>/dev/null
    openssl ec -in "$e/sig.key" -pubout -out "$k/deploy/cosign.pub" 2>/dev/null
    openssl dgst -sha256 -sign "$e/sig.key" "$k/pakt-1.2.0-amd64.tar" | base64 > "$k/pakt-1.2.0-amd64.tar.sig"
    local arch="$k/pakt-1.2.0-amd64.tar"
    env="$r/opt/pakt/deploy/.env"
    run() {
        local tty=()
        : > "$e/log"
        if [ -n "${ANSWERS:-}" ]; then printf '%b' "$ANSWERS" > "$e/tty"; tty=(PAKT_TTY="$e/tty"); fi
        mkdir -p "$r/etc/ssl/certs"; : > "$r/etc/ssl/certs/ca-certificates.crt"
        env -u https_proxy -u HTTPS_PROXY -u http_proxy -u HTTP_PROXY -u no_proxy -u NO_PROXY -u PAKT_TTY -u PI_ROOT -u PAKT_TEST_BIS PATH="$e/bin:$PATH" LANG=de_DE.UTF-8 PAKT_LANG=de NO_COLOR=1 \
            PAKT_OS_RELEASE="$e/os-release" PI_SS="$e/bin/ss" PI_DOCKER="$e/bin/docker" PI_CURL="$e/bin/curl-mock" MOCK_LOG="$e/log" \
            PI_ROOT="$r" PAKT_TEST_BIS="${TEST_UNTIL_AGE:-key}" ${TTY_OFF:+PAKT_TTY_AUS="$TTY_OFF"} "${tty[@]}" \
            bash "$k/deploy/server-setup.sh" "$@" >"$e/out" 2>"$e/err" </dev/null
        rc=$?
    }
    new_root() { rm -rf "$r"; mkdir -p "$r/opt"; rm -rf "$r/opt/pakt"; cp -a "$k" "$r/opt/pakt"; }
    local common=(--yes --tls internal --port 8443 --updates no --auto-updates no --auto-restart no --no-firewall --location intranet --domain pakt.corp.example --archive "$arch" --source "$r/opt/pakt")

    # Without a terminal --backup-key-generate is an error, before any change
    new_root
    ANSWERS='' run "${common[@]}" --backup-key-generate
    if [ "$rc" -ne 0 ]; then ok; else fail "without terminal: exit 0"; fi
    gleich "without terminal: hint about --backup-key" 1 "$(grep -c -- '--backup-key[^-]' "$e/err")"
    gleich "without terminal: nothing executed" "" "$(cat "$e/log")"
    if [ -e "$env" ]; then fail "without terminal: .env created"; else ok; fi

    # With a terminal: the key is created and confirmed, only the public part ends up in .env
    new_root
    TTY_OFF="$aus/run" ANSWERS='ZX7K\n' run "${common[@]}" --backup-key-generate
    gleich "generate: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    gleich "generate: BACKUP_AGE_RECIPIENT" "$pub" "$(pi_env_value "$env" BACKUP_AGE_RECIPIENT)"
    if grep -q "$secret" "$aus/run"; then ok; else fail "generate: box does not show the key"; fi
    if grep -q '^docker load' "$e/log"; then ok; else fail "generate: images not loaded"; fi
    if grep -q '^docker compose up' "$e/log"; then fail "generate: compose up before the end of the test"; else ok; fi
    if grep -q 'age-keygen' "$e/log"; then ok; else fail "generate: age-keygen not from the backup image"; fi
    if grep -q 'pakt-backup:1.2.0' "$e/log"; then ok; else fail "generate: wrong image"; fi
    if grep -q -- '--network none' "$e/log"; then ok; else fail "generate: network not blocked"; fi
    gleich "generate: key stored nowhere" "" "$(grep -rlE "AGE-SECRET-KEY-1[0-9A-Z]" "$T" 2>/dev/null)"
    # Before the key, Compose sees a placeholder (pull), "up" never (reads .env)
    gleich "generate: pull with placeholder" "environment pull: set" "$(grep '^environment pull' "$e/log")"
    new_root
    TEST_UNTIL_AGE=none ANSWERS='ZX7K\n' run "${common[@]}" --tls letsencrypt --backup-key-generate
    gleich "generate up to up: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed "s/^/    /" "$e/err" >&2
    gleich "generate up to up: placeholder only on pull" "environment pull: set" "$(grep '^environment' "$e/log" | head -n 1)"
    gleich "generate up to up: up without placeholder" "environment up: " "$(grep '^environment up' "$e/log")"
    gleich "generate up to up: placeholder not in .env" "$pub" "$(pi_env_value "$env" BACKUP_AGE_RECIPIENT)"
    # Build from source and registry image
    new_root
    ANSWERS='ZX7K\n' run --yes --tls internal --port 8443 --updates no --auto-updates no --auto-restart no --no-firewall --location intranet \
        --domain pakt.corp.example --source "$r/opt/pakt" --backup-key-generate
    gleich "generate build: exit" 0 "$rc"
    gleich "generate build: build with placeholder" "environment build: set" "$(grep '^environment build' "$e/log")"
    new_root
    ANSWERS='ZX7K\n' run --yes --tls internal --port 8443 --updates no --auto-updates no --auto-restart no --no-firewall --location intranet \
        --domain pakt.corp.example --source "$r/opt/pakt" --image ghcr.io/x/pakt --version 1.2.0 --backup-key-generate
    gleich "generate image: exit" 0 "$rc"
    gleich "generate image: pull with placeholder" "environment pull: set" "$(grep '^environment pull' "$e/log")"
    if grep -q 'ghcr.io/x/pakt-backup:1.2.0' "$e/log"; then ok; else fail "generate image: backup image"; fi
    # wrong confirmation, then the right one
    new_root
    ANSWERS='nein\nZX7K\n' run "${common[@]}" --backup-key-generate
    gleich "generate: second attempt exit" 0 "$rc"
    gleich "generate: second attempt BACKUP_AGE_RECIPIENT" "$pub" "$(pi_env_value "$env" BACKUP_AGE_RECIPIENT)"
    # Abort at the confirmation: no entry, nothing started
    new_root
    ANSWERS='x\n' run "${common[@]}" --backup-key-generate
    gleich "Ctrl+D at confirmation: exit" 130 "$rc"
    gleich "Ctrl+D at confirmation: no entry" "" "$(pi_env_value "$env" BACKUP_AGE_RECIPIENT)"

    # Nothing works without the archive signature check: an invalid signature stops before the key
    new_root
    printf 'bogus' | base64 > "$r/opt/pakt/pakt-1.2.0-amd64.tar.sig"
    ANSWERS='ZX7K\n' run "${common[@]}" --archive "$r/opt/pakt/pakt-1.2.0-amd64.tar" --backup-key-generate
    if [ "$rc" -ne 0 ]; then ok; else fail "invalid signature: exit 0"; fi
    gleich "invalid signature: no key generated" 0 "$(grep -c age-keygen "$e/log")"

    # An existing key is never replaced
    new_root
    local vorh; vorh="age1$(printf 'p%.0s' $(seq 58))"
    printf 'BACKUP_AGE_RECIPIENT=%s\n' "$vorh" > "$r/opt/pakt/deploy/.env"
    ANSWERS='ZX7K\n' run "${common[@]}" --backup-key-generate
    gleich "existing: exit" 0 "$rc"
    gleich "existing: key unchanged" "$vorh" "$(pi_env_value "$env" BACKUP_AGE_RECIPIENT)"
    gleich "existing: not generated" 0 "$(grep -c age-keygen "$e/log")"
    if grep -q 'deploy/.env' "$e/out" && grep -qi 'schlüssel' "$e/out"; then ok; else fail "existing: hint missing"; fi
    ANSWERS='ZX7K\n' run "${common[@]}" --backup-key-generate --lang en
    if grep -q 'will not be replaced' "$e/out"; then ok; else fail "existing: English hint missing"; fi
    rm -rf "$aus"
    unset PAKT_TTY_AUS PI_DOCKER PI_ROOT MOCK_LOG
}

section_network() {
    # shellcheck source=/dev/null
    . "$root/deploy/installer-lib.sh" || { echo "installer-lib.sh cannot be loaded" >&2; exit 1; }
    local e="$T/network" k="$T/network/package" r="$T/network/root" env apt="$T/network/apt" age rc h
    mkdir -p "$e" "$apt/sources.list.d"
    mock_create "$e/bin"
    printf 'ID=debian\nVERSION_ID="13"\nVERSION_CODENAME=trixie\nPRETTY_NAME="Debian GNU/Linux 13 (trixie)"\n' > "$e/os-release"
    age="age1$(printf 'q%.0s' $(seq 58))"
    env="$r/opt/pakt/deploy/.env"
    pi_language de
    # Package sources: .sources (deb822, with port), sources.list with options, .list; scheme and port are kept
    printf 'Types: deb\nURIs: http://deb.debian.org/debian https://mirror.corp.example/debian\nSuites: trixie\n\nTypes: deb\nURIs: http://aptcache.corp.example:3142/security.debian.org/debian-security\nSuites: trixie-security\n' > "$apt/sources.list.d/debian.sources"
    printf '# Kommentar\ndeb [arch=amd64 signed-by=/x.gpg] http://ftp.de.debian.org/debian trixie main\ndeb cdrom:[Debian]/ trixie main\ndeb http://mirror.corp.example:3142/debian trixie main\ndeb http://user:pw@internal.corp.example/debian trixie main\n' > "$apt/sources.list"
    printf 'deb https://download.docker.com/linux/debian trixie stable\n' > "$apt/sources.list.d/docker.list"
    export PI_APT_DIR="$apt" PI_CURL="$e/bin/curl-mock"

    # pi_targets_determine (1 = Docker missing, second argument: --image): scheme://host[:port]
    local z
    z="$(pi_targets_determine 1 "")"
    for h in http://deb.debian.org https://mirror.corp.example http://aptcache.corp.example:3142 http://ftp.de.debian.org \
        http://mirror.corp.example:3142 http://internal.corp.example https://download.docker.com https://registry-1.docker.io \
        https://auth.docker.io https://production.cloudflare.docker.com; do
        gleich "targets without Docker: $h" 1 "$(grep -cx "$h" <<<"$z")"
    done
    gleich "targets: no cdrom" 0 "$(grep -c cdrom <<<"$z")"
    gleich "targets: credentials not in the list" 0 "$(grep -c 'user' <<<"$z")"
    gleich "targets: no gcr.io without --image" 0 "$(grep -c 'gcr.io$' <<<"$z")"
    gleich "targets: no duplicates" "$(sort <<<"$z" | uniq | wc -l)" "$(wc -l <<<"$z")"
    rm -f "$apt/sources.list.d/docker.list"
    z="$(pi_targets_determine "" "")"
    gleich "targets with Docker: no download.docker.com" 0 "$(grep -c 'download.docker.com$' <<<"$z")"
    gleich "targets with Docker: deb.debian.org" 1 "$(grep -cx http://deb.debian.org <<<"$z")"
    z="$(pi_targets_determine "" ghcr.io/example/pakt)"
    gleich "targets with --image: ghcr.io" 1 "$(grep -cx https://ghcr.io <<<"$z")"
    gleich "targets with --image: gcr.io" 1 "$(grep -cx https://gcr.io <<<"$z")"
    z="$(pi_targets_determine "" registry.corp.example:5000/pakt)"
    gleich "targets with --image and port" 1 "$(grep -cx https://registry.corp.example:5000 <<<"$z")"
    z="$(pi_targets_determine "" example/pakt)"
    gleich "targets with Docker Hub image: no further host" 0 "$(grep -c '//example' <<<"$z")"
    gleich "display https without scheme" registry-1.docker.io "$(pi_target_display https://registry-1.docker.io)"
    gleich "display http with scheme and port" http://mirror.corp.example:3142 "$(pi_target_display http://mirror.corp.example:3142)"
    # Only simple sources for the following tests
    printf 'Types: deb\nURIs: http://deb.debian.org/debian https://mirror.corp.example/debian\nSuites: trixie\n' > "$apt/sources.list.d/debian.sources"
    printf '# Kommentar\ndeb [arch=amd64 signed-by=/x.gpg] http://ftp.de.debian.org/debian trixie main\n' > "$apt/sources.list"
    # Ubuntu 24.04: sources.list with comments only, sources in ubuntu.sources; both scripts run with set -euo pipefail
    # and read the list via mapfile < <(…): a file without a deb line must not break the list
    local u="$T/network/apt-ubuntu"
    mkdir -p "$u/sources.list.d"
    printf '# Ubuntu sources have moved to /etc/apt/sources.list.d/ubuntu.sources\n' > "$u/sources.list"
    printf 'Types: deb\nURIs: http://archive.ubuntu.com/ubuntu/\nSuites: noble\n\nTypes: deb\nURIs: http://security.ubuntu.com/ubuntu/\n' > "$u/sources.list.d/ubuntu.sources"
    : > "$u/sources.list.d/leer.list"
    z="$(PI_APT_DIR="$u" bash -c 'set -euo pipefail; . "$1"; mapfile -t l < <(pi_targets_determine 1 ""); printf "%s\n" "${l[@]}"' _ "$root/deploy/installer-lib.sh")"
    for h in http://archive.ubuntu.com http://security.ubuntu.com https://registry-1.docker.io https://download.docker.com; do
        gleich "targets Ubuntu 24.04 (set -e): $h" 1 "$(grep -cx "$h" <<<"$z")"
    done

    # pi_reachable: exit codes of curl
    succeeds "reachable ok" pi_reachable a.corp.example
    MOCK_CURL="a.corp.example:direkt=7" pi_reachable a.corp.example; gleich "reachable network" 1 $?
    MOCK_CURL="a.corp.example:direkt=60" pi_reachable a.corp.example; gleich "reachable tls" 60 $?
    MOCK_CURL="a.corp.example:direkt=7 a.corp.example:proxy=0" pi_reachable a.corp.example http://p.corp.example:3128; gleich "reachable via proxy" 0 $?
    MOCK_CURL="a.corp.example:proxy=60 a.corp.example:ca=0" pi_reachable a.corp.example http://p.corp.example:3128 /x.pem; gleich "reachable with CA" 0 $?
    # Scheme and port of the target: http mirror without TLS, apt-cacher-ng on 3142; proxy for http:// via http_proxy
    : > "$e/curl.log"
    MOCK_CURL_LOG="$e/curl.log" MOCK_CURL="https://apt.corp.example:direkt=7" pi_reachable http://apt.corp.example; gleich "reachable http mirror" 0 $?
    MOCK_CURL_LOG="$e/curl.log" pi_reachable http://mirror.corp.example:3142; gleich "reachable with port" 0 $?
    MOCK_CURL_LOG="$e/curl.log" MOCK_CURL="http://apt.corp.example:direkt=7 apt.corp.example:proxy=0" pi_reachable http://apt.corp.example http://p.corp.example:3128
    gleich "reachable http via proxy" 0 $?
    gleich "reachable: addresses checked" "http://apt.corp.example/ direkt|http://mirror.corp.example:3142/ direkt|http://apt.corp.example/ proxy" "$(paste -sd'|' "$e/curl.log")"
    gleich "mask proxy" "http://user:***@proxy.corp.example:3128" "$(pi_proxy_maske http://user:secret@proxy.corp.example:3128)"
    gleich "proxy without credentials" "http://proxy.corp.example:3128" "$(pi_proxy_maske http://proxy.corp.example:3128)"

    package() { rm -rf "$1"; mkdir -p "$1"; cp -a "$root/deploy" "$1/"; rm -f "$1/deploy/.env"; : > "$1/pakt-1.2.0-amd64.tar"; }
    run() {
        local tty=()
        : > "$e/log"
        if [ -n "${ANSWERS:-}" ]; then printf '%b' "$ANSWERS" > "$e/tty"; tty=(PAKT_TTY="$e/tty"); fi
        env -u https_proxy -u HTTPS_PROXY -u http_proxy -u HTTP_PROXY -u no_proxy -u NO_PROXY -u PAKT_TTY -u PI_ROOT -u PAKT_TEST_BIS -u PAKT_TTY_AUS PATH="$e/bin:$PATH" LANG=de_DE.UTF-8 PAKT_LANG=de NO_COLOR=1 ${PROXY_ENV:+https_proxy="$PROXY_ENV"} \
            PAKT_OS_RELEASE="$e/os-release" PI_SS="$e/bin/ss" PI_DOCKER="$e/bin/docker" MOCK_LOG="$e/log" \
            ${ROOT:+PI_ROOT="$ROOT"} ${ROOT:+PAKT_TEST_BIS=${TEST_UNTIL:-env}} "${tty[@]}" \
            bash "$k/deploy/server-setup.sh" "$@" >"$e/out" 2>"$e/err" </dev/null
        rc=$?
    }
    # The connectivity check needs the system certificate store (below PI_ROOT); without it the check is skipped
    new_root() { rm -rf "$r"; mkdir -p "$r/opt" "$r/etc/ssl/certs"; : > "$r/etc/ssl/certs/ca-certificates.crt"; package "$r/opt/pakt"; }
    value() { sed -n "s/^$1=//p" "$e/out"; }
    k="$e/package"; package "$k"
    local base=(--location intranet --tls internal --port 8443 --domain pakt.corp.example --backup-key "$age" --updates no --auto-updates no --auto-restart no --no-firewall --archive "$k/pakt-1.2.0-amd64.tar")
    local dry=(--dry-run --source "$k" "${base[@]}")
    local P=http://proxy.corp.example:3128 REG_DIRECT="registry-1.docker.io:direkt=7"

    # Everything reachable: no proxy question, no proxy
    ANSWERS='' run "${dry[@]}"
    gleich "all reachable: exit" 0 "$rc"
    gleich "all reachable: proxy empty" "" "$(value proxy)"
    if grep -q 'registry-1.docker.io' "$e/err" && grep -q '✓' "$e/err" && ! grep -q '✗' "$e/err"; then ok; else fail "all reachable: list missing"; fi
    ANSWERS='\n' run "${dry[@]}"
    gleich "all reachable with terminal: no question" 0 "$(grep -c 'Proxy (leer' "$e/err")"

    # Registry not reachable directly: question, the answer is used
    MOCK_CURL="$REG_DIRECT" ANSWERS="$P\n" run "${dry[@]}"
    gleich "proxy asked: exit" 0 "$rc"
    gleich "proxy asked: proxy" "$P" "$(value proxy)"
    if grep -q '✗ registry-1.docker.io' "$e/err"; then ok; else fail "proxy asked: ✗ missing: $(cat "$e/err")"; fi
    PROXY_ENV="$P" MOCK_CURL="$REG_DIRECT" ANSWERS='\n' run "${dry[@]}"
    gleich "proxy default https_proxy" "$P" "$(value proxy)"
    MOCK_CURL="$REG_DIRECT" ANSWERS='\n' run "${dry[@]}"
    if [ "$rc" -ne 0 ]; then ok; else fail "proxy empty: exit 0"; fi
    if grep -q 'IT freigeben' "$e/err"; then ok; else fail "proxy empty: hint missing"; fi
    MOCK_CURL="$REG_DIRECT" ANSWERS="proxy\n$P\n" run "${dry[@]}"
    gleich "proxy invalid then valid" "$P" "$(value proxy)"

    # Without a terminal: abort with the host in the message; with --proxy the check goes through the proxy
    MOCK_CURL="$REG_DIRECT" ANSWERS='' run "${dry[@]}"
    if [ "$rc" -ne 0 ]; then ok; else fail "without terminal: exit 0"; fi
    if grep -q 'registry-1.docker.io' "$e/err" && grep -q 'IT freigeben' "$e/err"; then ok; else fail "without terminal: host/hint missing"; fi
    MOCK_CURL="$REG_DIRECT" ANSWERS='' run "${dry[@]}" --proxy "$P"
    gleich "without terminal with --proxy: exit" 0 "$rc"
    gleich "without terminal with --proxy: proxy" "$P" "$(value proxy)"
    MOCK_CURL="registry-1.docker.io:proxy=7" ANSWERS='' run "${dry[@]}" --proxy "$P"
    if [ "$rc" -ne 0 ]; then ok; else fail "--proxy without success: exit 0"; fi
    if grep -q 'registry-1.docker.io' "$e/err"; then ok; else fail "--proxy without success: host missing"; fi

    # TLS inspection: error 60 via the proxy, CA question
    local ca="$e/proxy-ca.pem" TLS="registry-1.docker.io:direkt=7 registry-1.docker.io:proxy=60 registry-1.docker.io:ca=0"
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -subj /CN=Firmen-CA -keyout "$e/ca.key" -out "$ca" 2>/dev/null
    MOCK_CURL="$TLS" ANSWERS="$P\n$ca\n" run "${dry[@]}"
    gleich "CA asked: exit" 0 "$rc"
    gleich "CA asked: proxy" "$P" "$(value proxy)"
    if grep -q 'TLS-Inspection' "$e/err"; then ok; else fail "CA asked: question missing"; fi
    MOCK_CURL="$TLS" ANSWERS="$P\n$e/nix.pem\n$ca\n" run "${dry[@]}"
    gleich "CA invalid then valid: exit" 0 "$rc"
    MOCK_CURL="$TLS" ANSWERS="$P\n\n" run "${dry[@]}"
    if [ "$rc" -ne 0 ]; then ok; else fail "CA empty: exit 0"; fi
    MOCK_CURL="$TLS" ANSWERS='' run "${dry[@]}" --proxy "$P" --proxy-ca "$ca"
    gleich "without terminal --proxy-ca: exit" 0 "$rc"
    MOCK_CURL="$TLS" ANSWERS='' run "${dry[@]}" --proxy "$P"
    if [ "$rc" -ne 0 ]; then ok; else fail "without terminal TLS without CA: exit 0"; fi
    # Transparent TLS inspection (certificate errors only, no proxy): like the loader, ask for the CA right away
    MOCK_CURL="registry-1.docker.io:direkt=60 registry-1.docker.io:ca=0" ANSWERS="$ca\n" run "${dry[@]}"
    gleich "TLS direct: exit" 0 "$rc"
    gleich "TLS direct: no proxy" "" "$(value proxy)"
    gleich "TLS direct: not asked for a proxy" 0 "$(grep -c 'Proxy (leer' "$e/err")"
    if grep -q 'TLS-Inspection' "$e/err"; then ok; else fail "TLS direct: CA question missing"; fi

    # apt sources with their own scheme and port: http mirror without TLS and apt-cacher-ng are reachable
    local apt_old="$e/apt-alt"
    rm -rf "$apt_old"; cp -a "$apt" "$apt_old"
    printf 'deb http://apt.corp.example/debian trixie main\ndeb http://aptcache.corp.example:3142/deb.debian.org/debian trixie main\n' > "$apt/sources.list"
    printf 'Types: deb\nURIs: http://mirror.corp.example:8080/debian\nSuites: trixie\n' > "$apt/sources.list.d/debian.sources"
    : > "$e/curl.log"
    MOCK_CURL_LOG="$e/curl.log" MOCK_CURL="https://apt.corp.example:direkt=7 https://aptcache.corp.example:direkt=7 https://mirror.corp.example:direkt=7" ANSWERS='' run "${dry[@]}"
    gleich "http mirror: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    for h in http://apt.corp.example/ http://aptcache.corp.example:3142/ http://mirror.corp.example:8080/ https://registry-1.docker.io/; do
        gleich "http mirror: checked $h" 1 "$(grep -c "^$h direkt\$" "$e/curl.log")"
    done
    if grep -q '✓ http://aptcache.corp.example:3142' "$e/err" && grep -q '✓ registry-1.docker.io' "$e/err"; then ok; else fail "http mirror: list: $(cat "$e/err")"; fi
    # Mixed: internal mirror only directly, Docker Hub and deb.debian.org only via the proxy -> DIRECT only for the mirror
    printf 'deb http://aptcache.corp.example:3142/debian trixie main\ndeb https://apt.corp.example/debian trixie main\n' > "$apt/sources.list"
    printf 'Types: deb\nURIs: http://deb.debian.org/debian\nSuites: trixie\n' > "$apt/sources.list.d/debian.sources"
    local GEMISCHT="$REG_DIRECT deb.debian.org:direkt=7 aptcache.corp.example:3142:proxy=7 apt.corp.example:proxy=7"
    new_root
    MOCK_CURL="$GEMISCHT" MOCK_PS='' ROOT="$r" ANSWERS="$P\n" run --yes "${base[@]}"
    gleich "mixed: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    local apc="$r/etc/apt/apt.conf.d/95pakt-proxy"
    gleich "mixed: proxy for apt" "Acquire::http::Proxy \"$P\";" "$(grep '^Acquire::http::Proxy "' "$apc" 2>/dev/null)"
    gleich "mixed: DIRECT http mirror" 1 "$(grep -cx 'Acquire::http::Proxy::aptcache.corp.example "DIRECT";' "$apc" 2>/dev/null)"
    gleich "mixed: DIRECT https mirror" 1 "$(grep -cx 'Acquire::https::Proxy::aptcache.corp.example "DIRECT";' "$apc" 2>/dev/null)"
    gleich "mixed: DIRECT https source" 1 "$(grep -cx 'Acquire::https::Proxy::apt.corp.example "DIRECT";' "$apc" 2>/dev/null)"
    gleich "mixed: no DIRECT for deb.debian.org" 0 "$(grep -c 'deb.debian.org' "$apc" 2>/dev/null)"
    gleich "mixed: no DIRECT for Docker Hub" 0 "$(grep -c 'docker' "$apc" 2>/dev/null)"
    gleich "mixed: apt file 0600" 600 "$(stat -c %a "$apc" 2>/dev/null)"
    # Without a proxy no DIRECT entries and no file
    new_root
    MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}"
    gleich "mixed without proxy: exit" 0 "$rc"
    if [ -e "$apc" ]; then fail "mixed without proxy: apt proxy file written"; else ok; fi
    rm -rf "$apt"; mv "$apt_old" "$apt"

    # Real run up to .env: proxy for apt, Docker drop-in and .env; drop-in before the first apt-get
    new_root
    MOCK_CURL="$REG_DIRECT" MOCK_PS='' ROOT="$r" ANSWERS="$P\n" run --yes "${base[@]}"
    gleich "real proxy: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    gleich "real proxy: apt https" "Acquire::https::Proxy \"$P\";" "$(grep '^Acquire::https::Proxy "' "$r/etc/apt/apt.conf.d/95pakt-proxy")"
    gleich "real proxy: apt http" "Acquire::http::Proxy \"$P\";" "$(grep '^Acquire::http::Proxy "' "$r/etc/apt/apt.conf.d/95pakt-proxy")"
    local dropin="$r/etc/systemd/system/docker.service.d/pakt-proxy.conf" denv="$r/etc/pakt/docker-proxy.env"
    gleich "real proxy: drop-in points to the file" "EnvironmentFile=/etc/pakt/docker-proxy.env" "$(grep '^EnvironmentFile' "$dropin" 2>/dev/null)"
    gleich "real proxy: drop-in without proxy address" 0 "$(grep -c 'proxy.corp\|PROXY' "$dropin")"
    gleich "real proxy: HTTPS_PROXY in the file" "HTTPS_PROXY=$P" "$(grep '^HTTPS_PROXY' "$denv" 2>/dev/null)"
    gleich "real proxy: HTTP_PROXY in the file" "HTTP_PROXY=$P" "$(grep '^HTTP_PROXY' "$denv" 2>/dev/null)"
    gleich "real proxy: NO_PROXY in the file" "NO_PROXY=localhost,127.0.0.1" "$(grep '^NO_PROXY' "$denv" 2>/dev/null)"
    gleich "real proxy: file 0600" 600 "$(stat -c %a "$denv")"
    gleich "real proxy: PAKT_PROXY" "$P" "$(pi_env_value "$env" PAKT_PROXY)"
    gleich "real proxy: PAKT_NO_PROXY" "db,pakt,caddy,backup,localhost,127.0.0.1,pakt.corp.example" "$(pi_env_value "$env" PAKT_NO_PROXY)"
    gleich "real proxy: no SSL_CERT_FILE" "" "$(pi_env_value "$env" PAKT_SSL_CERT_FILE)"
    if [ -n "$(pi_env_value "$env" POSTGRES_PASSWORD)" ]; then ok; else fail "real proxy: .env without password"; fi
    z="$(grep -n '^systemctl daemon-reload' "$e/log" | head -n 1 | cut -d: -f1)"
    h="$(grep -n '^apt-get ' "$e/log" | head -n 1 | cut -d: -f1)"
    if [ -n "$z" ] && [ -n "$h" ] && [ "$z" -lt "$h" ]; then ok; else fail "real proxy: daemon-reload not before the first apt-get: $(cat "$e/log")"; fi
    if grep -q '^systemctl restart docker' "$e/log"; then ok; else fail "real proxy: Docker not restarted (nothing else running)"; fi
    # Repetition: .env provides the proxy as the default
    MOCK_CURL="$REG_DIRECT" ANSWERS='' run --dry-run --source "$r/opt/pakt" "${base[@]}"
    gleich "repeat: proxy from .env" "$P" "$(value proxy)"

    # With a CA: copy, system store, .env
    new_root
    MOCK_CURL="$TLS" MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy "$P" --proxy-ca "$ca"
    gleich "real CA: exit" 0 "$rc"
    if cmp -s "$ca" "$r/opt/pakt/deploy/tls/proxy-ca.pem"; then ok; else fail "real CA: deploy/tls/proxy-ca.pem missing"; fi
    if cmp -s "$ca" "$r/usr/local/share/ca-certificates/pakt-proxy-ca.crt"; then ok; else fail "real CA: system store missing"; fi
    if grep -q '^update-ca-certificates' "$e/log"; then ok; else fail "real CA: update-ca-certificates not called"; fi
    gleich "real CA: SSL_CERT_FILE" /etc/pakt/tls/proxy-ca.pem "$(pi_env_value "$env" PAKT_SSL_CERT_FILE)"
    # Repetition without --proxy-ca: the existing CA from deploy/tls is used again
    MOCK_CURL="$TLS" ANSWERS='' run --dry-run --source "$r/opt/pakt" "${base[@]}"
    gleich "repeat CA: exit" 0 "$rc"

    # No proxy needed: nothing written
    new_root
    MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}"
    gleich "real without proxy: exit" 0 "$rc"
    if [ -e "$r/etc/apt/apt.conf.d/95pakt-proxy" ] || [ -e "$r/etc/systemd/system/docker.service.d/pakt-proxy.conf" ]; then fail "real without proxy: proxy files written"; else ok; fi
    gleich "real without proxy: no active PAKT_PROXY" 0 "$(grep -c '^PAKT_PROXY=' "$env")"
    if grep -q 'daemon-reload' "$e/log"; then fail "real without proxy: daemon-reload"; else ok; fi

    # Other containers and a proxy needed
    new_root
    MOCK_CURL="$REG_DIRECT" MOCK_PS=abc ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy "$P"
    if [ "$rc" -ne 0 ]; then ok; else fail "foreign containers without terminal: exit 0"; fi
    if grep -q 'Docker' "$e/err" && grep -q 'neu gestartet' "$e/err"; then ok; else fail "foreign containers without terminal: hint missing"; fi
    gleich "foreign containers without terminal: nothing executed" "" "$(cat "$e/log")"
    if [ -e "$r/etc/apt/apt.conf.d/95pakt-proxy" ] || [ -e "$env" ]; then fail "foreign containers without terminal: files written"; else ok; fi
    MOCK_CURL="$REG_DIRECT" MOCK_PS=abc ROOT="$r" ANSWERS='n\n' run --yes "${base[@]}" --proxy "$P"
    if [ "$rc" -ne 0 ]; then ok; else fail "restart declined: exit 0"; fi
    gleich "restart declined: nothing executed" "" "$(cat "$e/log")"
    MOCK_CURL="$REG_DIRECT" MOCK_PS=abc ANSWERS='j\n' run "${dry[@]}" --proxy "$P"
    gleich "restart accepted dry run: exit" 0 "$rc"
    gleich "restart accepted dry run: nothing executed" "" "$(cat "$e/log")"
    if grep -q 'Neustart' "$e/err"; then ok; else fail "restart accepted: summary without restart"; fi
    MOCK_CURL="$REG_DIRECT" MOCK_PS=abc ROOT="$r" ANSWERS='j\n' run --yes "${base[@]}" --proxy "$P"
    gleich "restart accepted real: exit" 0 "$rc"
    z="$(grep -n '^systemctl daemon-reload' "$e/log" | head -n 1 | cut -d: -f1)"
    h="$(grep -n '^systemctl restart docker' "$e/log" | head -n 1 | cut -d: -f1)"
    if [ -n "$z" ] && [ -n "$h" ] && [ "$z" -lt "$h" ]; then ok; else fail "restart accepted real: daemon-reload/restart missing: $(cat "$e/log")"; fi
    # Drop-in already up to date: no restart needed, no question
    MOCK_CURL="$REG_DIRECT" MOCK_PS=abc ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy "$P"
    gleich "drop-in current despite containers: exit" 0 "$rc"
    if grep -q '^systemctl restart docker' "$e/log"; then fail "drop-in current: restart"; else ok; fi

    # Credentials in the proxy: never printed, files 0600
    local PU=http://anna:secret@proxy.corp.example:3128
    MOCK_CURL="$REG_DIRECT" ANSWERS='' run "${dry[@]}" --proxy "$PU"
    gleich "credentials dry run: exit" 0 "$rc"
    gleich "credentials dry run: stdout masked" "http://anna:***@proxy.corp.example:3128" "$(value proxy)"
    gleich "credentials dry run: password not printed" 0 "$(cat "$e/out" "$e/err" | grep -c secret)"
    new_root
    MOCK_CURL="$REG_DIRECT" MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy "$PU"
    gleich "credentials real: exit" 0 "$rc"
    gleich "credentials real: password not printed" 0 "$(cat "$e/out" "$e/err" | grep -c secret)"
    gleich "credentials: apt file 0600" 600 "$(stat -c %a "$r/etc/apt/apt.conf.d/95pakt-proxy")"
    gleich "credentials: environment file 0600" 600 "$(stat -c %a "$r/etc/pakt/docker-proxy.env")"
    gleich "credentials: not in the drop-in" 0 "$(grep -c secret "$r/etc/systemd/system/docker.service.d/pakt-proxy.conf")"
    gleich "credentials: in the environment file" "HTTPS_PROXY=$PU" "$(grep '^HTTPS_PROXY' "$r/etc/pakt/docker-proxy.env")"
    gleich "credentials: .env 0600" 600 "$(stat -c %a "$env")"
    gleich "credentials: .env contains the URL" "$PU" "$(pi_env_value "$env" PAKT_PROXY)"
    # Percent-encoding in the password stays unchanged (EnvironmentFile knows no specifiers)
    new_root
    MOCK_CURL="$REG_DIRECT" MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy "http://anna:p%40ss@proxy.corp.example:3128"
    if grep -q '^HTTPS_PROXY=http://anna:p%40ss@' "$r/etc/pakt/docker-proxy.env"; then ok; else fail "environment file: password changed"; fi

    # Only --proxy-ca (TLS inspection without proxy): the CA is configured everywhere, no proxy
    new_root
    MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy-ca "$ca"
    gleich "CA only: exit" 0 "$rc"
    if cmp -s "$ca" "$r/opt/pakt/deploy/tls/proxy-ca.pem"; then ok; else fail "CA only: deploy/tls/proxy-ca.pem missing"; fi
    if cmp -s "$ca" "$r/usr/local/share/ca-certificates/pakt-proxy-ca.crt"; then ok; else fail "CA only: system store missing"; fi
    if grep -q '^update-ca-certificates' "$e/log"; then ok; else fail "CA only: update-ca-certificates missing"; fi
    gleich "CA only: SSL_CERT_FILE" /etc/pakt/tls/proxy-ca.pem "$(pi_env_value "$env" PAKT_SSL_CERT_FILE)"
    gleich "CA only: no PAKT_PROXY" 0 "$(grep -c '^PAKT_PROXY=' "$env")"
    if [ -e "$r/etc/apt/apt.conf.d/95pakt-proxy" ] || [ -e "$r/etc/systemd/system/docker.service.d/pakt-proxy.conf" ] || [ -e "$r/etc/pakt/docker-proxy.env" ]; then fail "CA only: proxy files written"; else ok; fi
    if grep -q '^systemctl restart docker' "$e/log"; then ok; else fail "CA only: Docker not restarted (new CA, nothing else running)"; fi
    # The same CA is already configured: other containers do not matter
    MOCK_PS=abc ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy-ca "$ca"
    gleich "CA only already entered, foreign containers: exit" 0 "$rc"
    if grep -q '^systemctl restart docker' "$e/log"; then fail "CA only already entered: restart"; else ok; fi
    # New CA, other containers, no terminal: abort before any change
    new_root
    MOCK_PS=abc ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy-ca "$ca"
    if [ "$rc" -ne 0 ]; then ok; else fail "new CA, foreign containers: exit 0"; fi
    gleich "new CA, foreign containers: nothing executed" "" "$(cat "$e/log")"
    if [ -e "$r/usr/local/share/ca-certificates/pakt-proxy-ca.crt" ] || [ -e "$env" ]; then fail "new CA, foreign containers: files written"; else ok; fi

    # The restart question names containers without a restart policy
    new_root
    MOCK_INSPECT=$'/webdienst always\n/altlast no\n/db unless-stopped' MOCK_CURL="$REG_DIRECT" MOCK_PS=abc ROOT="$r" ANSWERS='n\n' run --yes "${base[@]}" --proxy "$P"
    if grep -q 'altlast' "$e/err" && ! grep -q 'webdienst\|/db' "$e/err"; then ok; else fail "containers without restart: list wrong: $(cat "$e/err")"; fi
    if grep -q 'alle Container' "$e/err"; then ok; else fail "restart question does not name all containers"; fi
    gleich "container list: nothing executed" "" "$(cat "$e/log")"

    # Without curl: connectivity check skipped, no abort
    PI_CURL=/nicht/present ANSWERS='' run "${dry[@]}" --proxy "$P"
    gleich "without curl: exit" 0 "$rc"
    gleich "without curl: proxy as given" "$P" "$(value proxy)"
    if grep -q 'übersprungen' "$e/err"; then ok; else fail "without curl: hint missing"; fi
    PI_CURL=/nicht/present ANSWERS="$P\n" run "${dry[@]}"
    gleich "without curl with terminal: proxy question" "$P" "$(value proxy)"
    PI_CURL=/nicht/present ANSWERS='\n' run "${dry[@]}"
    gleich "without curl, question empty: exit" 0 "$rc"
    gleich "without curl, question empty: no proxy" "" "$(value proxy)"
    PI_CURL=/nicht/present ANSWERS='' run "${dry[@]}"
    gleich "without curl, without terminal and proxy: exit" 0 "$rc"
    # Without a certificate store: also skipped; apt installs ca-certificates before update-ca-certificates
    rm -rf "$r"; mkdir -p "$r/opt"; package "$r/opt/pakt"
    MOCK_PS='' ROOT="$r" ANSWERS='' run --yes "${base[@]}" --proxy-ca "$ca"
    gleich "without certificate list: exit" 0 "$rc"
    if grep -q 'übersprungen' "$e/err"; then ok; else fail "without certificate list: hint missing"; fi
    z="$(grep -n '^apt-get -y -q install ca-certificates curl$' "$e/log" | head -n 1 | cut -d: -f1)"
    h="$(grep -n '^update-ca-certificates' "$e/log" | head -n 1 | cut -d: -f1)"
    if [ -n "$z" ] && [ -n "$h" ] && [ "$z" -lt "$h" ]; then ok; else fail "without certificate list: install before update-ca-certificates missing: $(cat "$e/log")"; fi

    # --image: the cosign check gets proxy and CA
    local without_archive=("${base[@]:0:${#base[@]}-2}")
    new_root
    MOCK_CURL="$TLS" MOCK_PS='' ROOT="$r" TEST_UNTIL=key ANSWERS='' run --yes "${without_archive[@]}" --image ghcr.io/example/pakt --version 1.2.0 --proxy "$P" --proxy-ca "$ca"
    gleich "cosign with proxy: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    if grep -q '^docker run .*-e HTTPS_PROXY -e HTTP_PROXY -e NO_PROXY' "$e/log"; then ok; else fail "cosign: -e HTTPS_PROXY missing: $(grep 'docker run' "$e/log")"; fi
    if grep -q "^cosign-environment HTTPS_PROXY=$P HTTP_PROXY=$P NO_PROXY=.*localhost" "$e/log"; then ok; else fail "cosign: values missing: $(grep environment "$e/log")"; fi
    if grep -q '^docker run .*/etc/ssl/certs/ca-certificates.crt:/ca-bundle.crt:ro .*-e SSL_CERT_FILE=/ca-bundle.crt' "$e/log"; then ok; else fail "cosign: certificate list missing: $(grep '^docker run' "$e/log")"; fi
    new_root
    MOCK_PS='' ROOT="$r" TEST_UNTIL=key ANSWERS='' run --yes "${without_archive[@]}" --image ghcr.io/example/pakt --version 1.2.0
    gleich "cosign without proxy: exit" 0 "$rc"
    if grep -q '^docker run' "$e/log" && ! grep -q '^docker run .*\(HTTPS_PROXY\|SSL_CERT_FILE\)' "$e/log"; then ok; else fail "cosign without proxy: unexpected proxy arguments"; fi

    # Credentials never in an argument list (/proc/<pid>/cmdline): Docker installation (curl), cosign (docker run) and
    # .env on repetition (PAKT_PROXY already present). sed, awk, env, grep … log their arguments.
    local av="$e/argv" prog echt
    rm -rf "$av"; mkdir -p "$av/later"
    for prog in sed awk env grep cat cut tr head tail mktemp mv chmod stat install dirname realpath cmp cp tee sort uniq; do
        echt="$(type -P "$prog")" || continue
        # shellcheck disable=SC2016  # $* and $ARGV_LOG apply inside the stand-in script
        printf '#!/bin/bash\nprintf "%%s\\n" "%s $*" >> "$ARGV_LOG"\nexec %q "$@"\n' "$prog" "$echt" > "$av/$prog"
    done
    # curl for the key from download.docker.com: logs arguments and proxy, downloads nothing
    cat > "$av/curl" <<'EOF'
#!/bin/bash
printf '%s\n' "curl $*" >> "$ARGV_LOG"
printf 'curl-environment https_proxy=%s\n' "${https_proxy:-}" >> "$ARGV_LOG.environment"
while [ $# -gt 0 ]; do [ "$1" != -o ] || : > "$2"; shift; done
exit 0
EOF
    # apt-get "installs" Docker: afterwards the Docker stand-in exists under PI_DOCKER
    printf '#!/bin/bash\ncase " $* " in *" docker-ce "*) ln -sf %q %q ;; esac\nexec %q "$@"\n' "$e/bin/mock" "$av/later/docker" "$e/bin/apt-get" > "$av/apt-get"
    chmod +x "$av"/*
    argv_run() {
        : > "$e/log"; : > "$e/argv.log"; : > "$e/argv.log.environment"
        env -u https_proxy -u HTTPS_PROXY -u http_proxy -u HTTP_PROXY -u no_proxy -u NO_PROXY -u PAKT_TTY -u PI_ROOT -u PAKT_TEST_BIS -u PAKT_TTY_AUS \
            PATH="$av:$e/bin:$PATH" LANG=de_DE.UTF-8 PAKT_LANG=de NO_COLOR=1 PAKT_OS_RELEASE="$e/os-release" PI_SS="$e/bin/ss" PI_DOCKER="$av/later/docker" \
            MOCK_LOG="$e/log" ARGV_LOG="$e/argv.log" MOCK_CURL="$REG_DIRECT" MOCK_PS='' PI_ROOT="$r" PAKT_TEST_BIS=key \
            PAKT_INSTALLER_PROXY="$PU" bash "$k/deploy/server-setup.sh" "$@" >"$e/out" 2>"$e/err" </dev/null
        rc=$?
    }
    new_root; rm -f "$av/later/docker"
    argv_run --yes "${without_archive[@]}" --image ghcr.io/example/pakt --version 1.2.0
    gleich "argv first run: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$e/err" >&2
    if grep -q '^apt-get .*install docker-ce' "$e/log"; then ok; else fail "argv first run: Docker not installed: $(cat "$e/log")"; fi
    if grep -q '^curl .*download.docker.com' "$e/argv.log" && grep -q '^sed \|^grep ' "$e/argv.log"; then ok; else fail "argv first run: log incomplete"; fi
    gleich "argv first run: password in no argument list" 0 "$(grep -c secret "$e/argv.log")"
    gleich "argv first run: password not in docker/apt arguments" 0 "$(grep -v '^cosign-environment' "$e/log" | grep -c secret)"
    gleich "argv first run: curl gets the proxy via the environment" "curl-environment https_proxy=$PU" "$(head -n 1 "$e/argv.log.environment")"
    if grep -q "^cosign-environment HTTPS_PROXY=$PU HTTP_PROXY=$PU NO_PROXY=.*localhost" "$e/log"; then ok; else fail "argv first run: cosign without proxy: $(grep environment "$e/log")"; fi
    gleich "argv first run: .env 0600" 600 "$(stat -c %a "$env")"
    argv_run --yes "${without_archive[@]}" --image ghcr.io/example/pakt --version 1.2.0
    gleich "argv repeat: exit" 0 "$rc"
    gleich "argv repeat: password in no argument list" 0 "$(grep -c secret "$e/argv.log")"
    gleich "argv repeat: PAKT_PROXY" "$PU" "$(pi_env_value "$env" PAKT_PROXY)"
    gleich "argv repeat: .env 0600" 600 "$(stat -c %a "$env")"
    gleich "argv repeat: PAKT_PROXY once" 1 "$(grep -c '^PAKT_PROXY=' "$env")"
    unset PI_APT_DIR PI_CURL
}

section_loader() {
    local l="$T/loader" www port rc
    mkdir -p "$l/bin" "$l/www/download" "$l/www/updates/pakt"
    www="$l/www"
    # Throwaway key (only here, never the real one)
    openssl ecparam -genkey -name prime256v1 -noout -out "$l/key.pem" 2>/dev/null
    openssl ec -in "$l/key.pem" -pubout -out "$l/cosign.pub" 2>/dev/null
    printf 'ID=debian\nPRETTY_NAME="Debian GNU/Linux 13 (trixie)"\n' > "$l/os-release"
    printf 'ID=fedora\nPRETTY_NAME="Fedora"\n' > "$l/os-release.fedora"
    # Release folder (update.json deliberately with spaces and a different field order)
    printf '{\n  "channels": {"stable": "1.2.0"},\n  "latest" : "1.2.0",\n  "versions": []\n}\n' > "$www/updates/pakt/update.json"
    python3 -I "$root/tools/release.py" bundle "$root" "$www/download/pakt-deploy-1.2.0.zip" --feed-url http://feed.example/update.json
    local a d
    for a in amd64 arm64; do printf 'archive-%s\n' "$a" > "$www/download/pakt-1.2.0-$a.tar"; done
    for d in "$www"/download/*; do openssl dgst -sha256 -sign "$l/key.pem" "$d" | base64 > "$d.sig"; done
    port="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')"
    python3 -m http.server "$port" --bind 127.0.0.1 --directory "$www" >/dev/null 2>&1 &
    SERVER_PID=$!
    for _ in $(seq 1 50); do curl -s -o /dev/null "http://127.0.0.1:$port/" && break; sleep 0.1; done

    # Building the loader
    fails "installer without --base-url" python3 -I "$root/tools/release.py" installer "$root" "$l/x.sh" --cosign-pub "$l/cosign.pub"
    fails "installer with quotation marks in the address" python3 -I "$root/tools/release.py" installer "$root" "$l/x.sh" --cosign-pub "$l/cosign.pub" --base-url "http://a'b"
    succeeds "build installer" python3 -I "$root/tools/release.py" installer "$root" "$l/pakt-installer.sh" --base-url "http://127.0.0.1:$port/" --cosign-pub "$l/cosign.pub"
    if grep -q '@@' "$l/pakt-installer.sh"; then fail "loader still contains placeholders"; else ok; fi
    if grep -q '^pi_ask()' "$l/pakt-installer.sh"; then ok; else fail "loader does not contain pi_ask"; fi
    gleich "loader executable" 755 "$(stat -c %a "$l/pakt-installer.sh")"
    if grep -q 'BEGIN PUBLIC KEY' "$l/pakt-installer.sh"; then ok; else fail "loader does not contain the key"; fi
    succeeds "loader syntax" bash -n "$l/pakt-installer.sh"
    # GitHub redirects release downloads to release-assets.githubusercontent.com; the preflight must check that host.
    if grep -q '^\[ "\$host" != github.com \] || extra=("https://release-assets.githubusercontent.com")$' "$l/pakt-installer.sh"; then ok; else fail "loader does not check release-assets.githubusercontent.com"; fi
    # The header names the two documented commands, not "curl … | sudo bash"
    gleich "loader without curl | sudo bash" 0 "$(grep -c '| *sudo bash' "$l/pakt-installer.sh")"
    if grep -q '^#   curl -fLO https://.*/pakt-installer.sh$' "$l/pakt-installer.sh" && grep -q '^#   sudo bash pakt-installer.sh' "$l/pakt-installer.sh"; then ok; else fail "loader: header without the two commands"; fi

    # Package
    gleich "bundle: feed address" "PAKT_UPDATE_FEED=http://feed.example/update.json" \
        "$(python3 -I -c 'import sys,zipfile; print(zipfile.ZipFile(sys.argv[1]).read("deploy/.env.example").decode())' "$www/download/pakt-deploy-1.2.0.zip" | grep '^PAKT_UPDATE_FEED=')"
    local names
    names="$(python3 -I -c 'import sys,zipfile; print("\n".join(zipfile.ZipFile(sys.argv[1]).namelist()))' "$www/download/pakt-deploy-1.2.0.zip")"
    if grep -qx 'deploy/installer-lib.sh' <<<"$names" && grep -qx 'deploy/tls/.keep' <<<"$names"; then ok; else fail "bundle: installer-lib.sh or tls/.keep missing"; fi

    # Stand-in programs
    # shellcheck disable=SC2016
    printf '#!/bin/sh\necho "ARGS $*"\necho "DL=${PAKT_DOWNLOAD_DIR:-}"\necho "PROXYENV=${PAKT_INSTALLER_PROXY:-}"\necho "OFFSET=${PAKT_PROGRESS_OFFSET:-}"\n' > "$l/setup"
    # shellcheck disable=SC2016
    printf '#!/bin/sh\n[ -z "${MOCK_RUNNING:-}" ] || echo abc123\n' > "$l/bin/docker"
    # curl: mode blocked = direct access blocked, proxy only; tls = the proxy also needs --cacert (otherwise exit 60)
    # LOADER_DIRECT="host[:port] …": these addresses are always reachable directly (internal mirror)
    cat > "$l/bin/curl" <<EOF
#!/bin/bash
echo "ARGV \$*" >> "\$LOADER_CURL_LOG"
echo "PROXY \${https_proxy:-}" >> "\$LOADER_CURL_LOG"
url="\${@: -1}"
host="\${url#*://}"; host="\${host%%/*}"
mode="\${LOADER_CURL_MODE:-}"
if [ "\$mode" = tlsdirekt ]; then case " \$* " in *" --cacert "*) ;; *) exit 60 ;; esac; mode=; fi
# base_only: the download address (127.0.0.1) reachable directly, all other addresses only via the proxy
if [ "\$mode" = base_only ]; then case "\$host" in 127.0.0.1:*) mode= ;; *) mode=blocked ;; esac; fi
case " \${LOADER_DIRECT:-} " in *" \$host "*) mode= ;; esac
if [ -n "\$mode" ]; then
    case " \$* " in *" --noproxy "*) exit 7 ;; esac
    if [ "\$mode" = tls ]; then case " \$* " in *" --cacert "*) ;; *) exit 60 ;; esac; fi
fi
# Never really query check addresses (apt sources, Docker Hub)
case "\$host" in 127.0.0.1:*) ;; *) exit 0 ;; esac
# Loader with an https base: the test server only speaks http
case "\$url" in https://*) set -- "\${@:1:\$#-1}" "http://\${url#https://}" ;; esac
unset https_proxy HTTPS_PROXY http_proxy
exec $(command -v curl) "\$@"
EOF
    cat > "$l/bin/apt-get" <<'EOF'
#!/bin/bash
echo "APT $*" >> "$LOADER_APT_LOG"
while [ $# -gt 0 ]; do
    if [ "$1" = -c ]; then
        echo "KONF $(stat -c %a "$2")" >> "$LOADER_APT_LOG"
        cat "$2" >> "$LOADER_APT_LOG"
        echo "$2" > "$LOADER_APT_LOG.konf"
    fi
    shift
done
printf '#!/bin/sh\nexec unzip "$@"\n' > "$LOADER_UNZIP"
chmod +x "$LOADER_UNZIP"
EOF
    sed -i "s#exec unzip#exec $(command -v unzip)#" "$l/bin/apt-get"
    printf '#!/bin/sh\nexit 100\n' > "$l/bin/apt-fail"
    chmod +x "$l/setup" "$l/bin/docker" "$l/bin/curl" "$l/bin/apt-get" "$l/bin/apt-fail"
    local target="$l/target" dl="$l/dl"
    mkdir -p "$l/apt/sources.list.d"
    printf 'Types: deb\nURIs: http://deb.debian.org/debian\nSuites: trixie\nComponents: main\n' > "$l/apt/sources.list.d/debian.sources"

    # loader_run ARG…: output in $l/out, $l/err; exit status in $rc
    # (environment: LOADER_ANSWERS = input, empty = no terminal; MOCK_RUNNING; LOADER_CURL_MODE; PI_ARCH; PI_UNZIP; PI_APT_GET; OS_FILE; LOADER_LANGUAGE = PAKT_LANG (default de); WITHOUT_FARBE = NO_COLOR (default 1))
    loader_run() {
        local tty=()
        : > "$l/curl.log"; : > "$l/apt.log"
        if [ -n "${LOADER_ANSWERS:-}" ]; then printf '%b' "$LOADER_ANSWERS" > "$l/tty"; tty=(PAKT_TTY="$l/tty"); fi
        env -u https_proxy -u HTTPS_PROXY -u http_proxy -u HTTP_PROXY -u PAKT_TTY LANG="${LOADER_LANG:-de_DE.UTF-8}" PAKT_LANG="${LOADER_LANGUAGE-de}" NO_COLOR="${WITHOUT_FARBE-1}" TERM="${TERMINAL:-xterm}" \
            PAKT_ZIEL="$target" PAKT_DOWNLOAD_DIR="$dl" PAKT_OS_RELEASE="${OS_FILE:-$l/os-release}" PI_ARCH="${PI_ARCH:-amd64}" \
            PAKT_EINRICHTEN="$l/setup" PI_APT_DIR="$l/apt" PI_DOCKER="$l/bin/docker" PI_CURL="$l/bin/curl" PI_APT_GET="${PI_APT_GET:-$l/bin/apt-get}" \
            LOADER_CURL_LOG="$l/curl.log" LOADER_APT_LOG="$l/apt.log" LOADER_UNZIP="$l/bin/unzip" PI_UNZIP="${PI_UNZIP:-$(command -v unzip)}" \
            ${MOCK_RUNNING:+MOCK_RUNNING=1} ${LOADER_CURL_MODE:+LOADER_CURL_MODE="$LOADER_CURL_MODE"} ${LOADER_DIRECT:+LOADER_DIRECT="$LOADER_DIRECT"} \
            "${tty[@]}" bash "${LOADER_SKRIPT:-$l/pakt-installer.sh}" "$@" >"$l/out" 2>"$l/err" </dev/null
        rc=$?
    }
    fresh() { rm -rf "$target" "$dl"; }

    # Success
    fresh; loader_run --domain pakt.example.com
    gleich "success: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$l/err" >&2
    if [ -f "$target/deploy/server-setup.sh" ]; then ok; else fail "success: server-setup.sh missing"; fi
    if grep -q "ARGS --archive $dl/1.2.0/pakt-1.2.0-amd64.tar --source $target --lang de --domain pakt.example.com" "$l/out"; then ok; else fail "success: arguments: $(cat "$l/out")"; fi
    if grep -q "^DL=$dl\$" "$l/out"; then ok; else fail "success: PAKT_DOWNLOAD_DIR not passed"; fi
    if [ -f "$dl/1.2.0/pakt-deploy-1.2.0.zip.sig" ] && [ -f "$dl/1.2.0/pakt-1.2.0-amd64.tar" ]; then ok; else fail "success: downloads missing"; fi
    fresh; PI_ARCH=arm64 loader_run
    if grep -q -- "--archive $dl/1.2.0/pakt-1.2.0-arm64.tar" "$l/out"; then ok; else fail "arm64: wrong archive: $(cat "$l/out")"; fi
    fresh; loader_run --lang en
    if grep -q -- '--lang en' "$l/out"; then ok; else fail "--lang en not passed on"; fi
    gleich "--lang passed on only once" 1 "$(grep -o -- '--lang' "$l/out" | wc -l)"
    # http base: no restriction on redirects; apt source checked with its own scheme
    gleich "http base: no --proto-redir" 0 "$(grep -c -- '--proto-redir' "$l/curl.log")"
    if grep -q '^ARGV .*http://deb.debian.org/$' "$l/curl.log"; then ok; else fail "loader: apt source not checked via http: $(grep ARGV "$l/curl.log" | head -5)"; fi
    # Language: English by default (also with a German locale), German with --lang de or PAKT_LANG=de
    fresh; LOADER_LANGUAGE='' loader_run
    if grep -q -- '--lang en' "$l/out"; then ok; else fail "loader default language not English: $(cat "$l/out")"; fi
    if grep -qx '\[1/13\] Checking the system' "$l/err"; then ok; else fail "loader default language: English steps missing: $(head -n 8 "$l/err")"; fi
    fresh; LOADER_LANGUAGE='' loader_run --lang de
    if grep -q -- '--lang de' "$l/out" && grep -qx '\[1/13\] System prüfen' "$l/err"; then ok; else fail "loader --lang de: $(cat "$l/out")"; fi
    # Plain output (no terminal): one line per step, no escape sequences; the setup continues at step 6
    gleich "loader plain: no escape sequences" 0 "$(grep -c $'\e' "$l/err")"
    for s in 1 2 3 4 5; do if grep -q "^\[$s/13\] " "$l/err"; then ok; else fail "loader plain: step $s/13 missing"; fi; done
    if grep -q '^OFFSET=5$' "$l/out"; then ok; else fail "loader: PAKT_PROGRESS_OFFSET not passed: $(cat "$l/out")"; fi
    # PAKT_TTY forces terminal output (colours, bar); NO_COLOR and --yes switch it off
    fresh; WITHOUT_FARBE='' LOADER_ANSWERS='\n' loader_run
    gleich "loader fancy: exit" 0 "$rc"
    if grep -q $'\e\\[' "$l/err" && grep -q '\[3/13\].*░.*15%' "$l/err"; then ok; else fail "loader fancy: colours or bar missing: $(head -n 12 "$l/err")"; fi
    fresh; LOADER_ANSWERS='\n' loader_run
    gleich "loader NO_COLOR: no escape sequences" 0 "$(grep -c $'\e' "$l/err")"
    fresh; WITHOUT_FARBE='' LOADER_ANSWERS='\n' loader_run --yes
    gleich "loader --yes: no escape sequences" 0 "$(grep -c $'\e' "$l/err")"
    if grep -q -- ' --yes' "$l/out"; then ok; else fail "loader: --yes not passed on"; fi
    # --help: usage without downloading anything
    fresh; loader_run --help
    gleich "loader --help: exit" 0 "$rc"
    if grep -q -- '--lang en|de' "$l/out" && grep -q 'PAKT_LANG=de' "$l/out" && grep -q -- '--proxy URL' "$l/out"; then ok; else fail "loader --help: $(cat "$l/out")"; fi
    if [ -e "$dl" ]; then fail "loader --help: loaded anyway"; else ok; fi
    # https base: downloads only follow redirects to https
    succeeds "build installer (https)" python3 -I "$root/tools/release.py" installer "$root" "$l/pakt-installer-https.sh" --base-url "https://127.0.0.1:$port" --cosign-pub "$l/cosign.pub"
    fresh; LOADER_SKRIPT="$l/pakt-installer-https.sh" loader_run
    gleich "https base: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$l/err" >&2
    gleich "https base: all downloads with --proto-redir =https" "$(grep -cE '^ARGV .*(/updates/pakt/update.json|/download/)' "$l/curl.log")" \
        "$(grep -E '^ARGV .*(/updates/pakt/update.json|/download/)' "$l/curl.log" | grep -c -- '--proto-redir =https')"
    if [ "$(grep -cE '^ARGV .*/download/' "$l/curl.log")" -ge 4 ]; then ok; else fail "https base: too few downloads"; fi

    # Tampered archive: nothing unpacked, the download stays
    cp "$www/download/pakt-1.2.0-amd64.tar" "$l/tar.orig"
    printf 'X' | dd of="$www/download/pakt-1.2.0-amd64.tar" bs=1 count=1 conv=notrunc 2>/dev/null
    fresh; loader_run
    if [ "$rc" -ne 0 ]; then ok; else fail "tampered archive: exit 0"; fi
    if grep -q 'Signatur' "$l/err"; then ok; else fail "tampered archive: message without signature: $(cat "$l/err")"; fi
    if [ ! -e "$target" ] || [ -z "$(ls -A "$target")" ]; then ok; else fail "tampered archive: target not empty"; fi
    if [ -d "$dl/1.2.0" ]; then ok; else fail "tampered archive: download folder gone"; fi
    gleich "tampered archive: nothing executed" "" "$(cat "$l/out")"
    fresh; LOADER_LANG=C loader_run --lang en
    if grep -q 'ignature' "$l/err"; then ok; else fail "tampered archive (en): $(cat "$l/err")"; fi
    cp "$l/tar.orig" "$www/download/pakt-1.2.0-amd64.tar"
    cp "$www/download/pakt-deploy-1.2.0.zip" "$l/zip.orig"
    printf 'X' | dd of="$www/download/pakt-deploy-1.2.0.zip" bs=1 count=1 conv=notrunc 2>/dev/null
    fresh; loader_run
    if [ "$rc" -ne 0 ] && [ ! -e "$target" ] && grep -q 'Signatur' "$l/err"; then ok; else fail "tampered zip: not aborted"; fi
    cp "$l/zip.orig" "$www/download/pakt-deploy-1.2.0.zip"

    # Architecture and operating system
    fresh; PI_ARCH=i386 loader_run
    if [ "$rc" -ne 0 ] && grep -q 'i386' "$l/err" && [ ! -e "$dl" ]; then ok; else fail "i386: $(cat "$l/err")"; fi
    fresh; OS_FILE="$l/os-release.fedora" loader_run
    if [ "$rc" -ne 0 ] && grep -q 'Fedora' "$l/err" && [ ! -e "$dl" ]; then ok; else fail "Fedora: not aborted"; fi

    # Existing installation: running -> abort without download; not running -> continue, .env stays
    fresh; mkdir -p "$target/deploy"; echo "PAKT_DOMAIN=alt" > "$target/deploy/.env"
    MOCK_RUNNING=1 loader_run
    if [ "$rc" -ne 0 ] && grep -q 'update.sh' "$l/err" && [ ! -e "$dl" ] && [ ! -f "$target/deploy/compose.yaml" ]; then ok; else fail "Pakt is running: $(cat "$l/err")"; fi
    loader_run
    gleich "repeat: exit" 0 "$rc"
    gleich "repeat: .env stays" "PAKT_DOMAIN=alt" "$(cat "$target/deploy/.env")"
    if [ -f "$target/deploy/server-setup.sh" ]; then ok; else fail "repeat: nothing unpacked"; fi

    # Proxy: command line; credentials only via the environment
    fresh; LOADER_CURL_MODE=blocked loader_run --proxy http://user:secret@proxy.corp.example:3128
    gleich "proxy switch: exit" 0 "$rc"
    if grep -q '^PROXYENV=http://user:secret@proxy.corp.example:3128$' "$l/out"; then ok; else fail "proxy not passed via the environment: $(cat "$l/out")"; fi
    if grep '^ARGS' "$l/out" | grep -q -- '--proxy http\|secret'; then fail "proxy in the arguments: $(cat "$l/out")"; else ok; fi
    if grep '^ARGV' "$l/curl.log" | grep -q secret; then fail "proxy password in curl arguments"; else ok; fi
    if grep -q '^PROXY http://user:secret@proxy.corp.example:3128' "$l/curl.log"; then ok; else fail "proxy not in curl's environment"; fi
    if grep -q secret "$l/err"; then fail "proxy password in the output"; else ok; fi
    fresh; loader_run --proxy 'proxy mit leerzeichen'
    if [ "$rc" -ne 0 ] && [ ! -e "$dl" ]; then ok; else fail "invalid proxy accepted"; fi
    # Direct access blocked, no terminal: abort with the address
    fresh; LOADER_CURL_MODE=blocked loader_run
    if [ "$rc" -ne 0 ] && grep -q "127.0.0.1:$port" "$l/err" && [ ! -e "$dl" ]; then ok; else fail "blocked without terminal: $(cat "$l/err")"; fi
    # Direct access blocked, with a terminal: question for the proxy
    fresh; LOADER_ANSWERS='http://proxy.corp.example:3128\n' LOADER_CURL_MODE=blocked loader_run
    gleich "proxy question: exit" 0 "$rc"
    if grep -q '^PROXYENV=http://proxy.corp.example:3128$' "$l/out" && ! grep '^ARGS' "$l/out" | grep -q -- '--proxy http'; then ok; else fail "proxy question: not passed on: $(cat "$l/out") $(cat "$l/err")"; fi
    fresh; LOADER_ANSWERS='\n' LOADER_CURL_MODE=blocked loader_run
    if [ "$rc" -ne 0 ] && [ ! -e "$dl" ]; then ok; else fail "proxy question empty: should abort"; fi
    # TLS inspection: CA question, first invalid, then valid
    openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes -keyout "$l/ca.key" -out "$l/ca.pem" -subj /CN=Testproxy -days 2 2>/dev/null
    fresh; LOADER_ANSWERS='http://proxy.corp.example:3128\n/nicht/da\n'"$l"'/ca.pem\n' LOADER_CURL_MODE=tls loader_run
    gleich "CA question: exit" 0 "$rc"
    if grep -q -- "--proxy-ca $l/ca.pem" "$l/out" && grep -q '^PROXYENV=http://proxy.corp.example:3128$' "$l/out"; then ok; else fail "CA not passed on: $(cat "$l/out") $(cat "$l/err")"; fi
    if grep -q -- "--cacert $l/ca.pem" "$l/curl.log"; then ok; else fail "downloads without --cacert"; fi
    fresh; LOADER_CURL_MODE=tls loader_run --proxy http://proxy.corp.example:3128 --proxy-ca "$l/ca.pem"
    gleich "CA switch: exit" 0 "$rc"
    fresh; LOADER_CURL_MODE=tls loader_run --proxy http://proxy.corp.example:3128
    if [ "$rc" -ne 0 ]; then ok; else fail "TLS error without CA without terminal: exit 0"; fi
    fresh; loader_run --proxy http://proxy.corp.example:3128 --proxy-ca /nicht/da
    if [ "$rc" -ne 0 ] && [ ! -e "$dl" ]; then ok; else fail "invalid CA accepted"; fi

    # Feed without a valid version (captive portal, broken response): message instead of a silent abort, nothing downloaded
    cp "$www/updates/pakt/update.json" "$l/update.orig"
    local feed_text
    for feed_text in '<html><body>Bitte anmelden</body></html>' '{"latest":"../x"}' '{"latest":""}'; do
        printf '%s\n' "$feed_text" > "$www/updates/pakt/update.json"
        fresh; loader_run
        if [ "$rc" -ne 0 ] && grep -q 'neueste Version' "$l/err" && [ ! -e "$dl" ] && [ ! -e "$target" ]; then ok; else fail "feed '$feed_text': rc=$rc $(cat "$l/err")"; fi
    done
    fresh; printf '<html></html>\n' > "$www/updates/pakt/update.json"; LOADER_LANG=C loader_run --lang en
    if [ "$rc" -ne 0 ] && grep -q 'latest version' "$l/err"; then ok; else fail "feed without latest (en): $(cat "$l/err")"; fi
    cp "$l/update.orig" "$www/updates/pakt/update.json"

    # Download folder: writable by others or a symlink -> abort, otherwise 0700
    fresh; mkdir -p "$dl"; chmod 777 "$dl"
    loader_run
    if [ "$rc" -ne 0 ] && grep -q "$dl" "$l/err" && [ ! -e "$dl/1.2.0" ]; then ok; else fail "open download folder: rc=$rc $(cat "$l/err")"; fi
    fresh; mkdir -p "$dl/1.2.0"; chmod 700 "$dl"; chmod 770 "$dl/1.2.0"
    loader_run
    if [ "$rc" -ne 0 ] && grep -q 'Ordner' "$l/err"; then ok; else fail "group-writable version folder: rc=$rc"; fi
    fresh; mkdir -p "$l/fremd"; ln -s "$l/fremd" "$dl"
    loader_run
    if [ "$rc" -ne 0 ] && [ -z "$(ls -A "$l/fremd")" ]; then ok; else fail "symlink accepted as download folder"; fi
    rm -rf "$l/fremd"
    fresh; LOADER_LANG=C loader_run; mkdir -p "$dl"; chmod 777 "$dl"; LOADER_LANG=C loader_run --lang en
    if [ "$rc" -ne 0 ] && grep -q 'writable by others' "$l/err"; then ok; else fail "open download folder (en): $(cat "$l/err")"; fi
    fresh; loader_run
    gleich "download folder permissions" "700 700" "$(stat -c %a "$dl") $(stat -c %a "$dl/1.2.0")"
    fresh; mkdir -p "$dl"; chmod 755 "$dl"; loader_run
    gleich "existing folder 755 (not writable): exit" 0 "$rc"

    # TLS error already in the direct check (transparent TLS inspection): ask for the CA right away, not for a proxy
    fresh; LOADER_ANSWERS="$l"'/ca.pem\n' LOADER_CURL_MODE=tlsdirekt loader_run
    gleich "TLS direct: exit" 0 "$rc"
    if grep -q -- "--proxy-ca $l/ca.pem" "$l/out" && grep -q '^PROXYENV=$' "$l/out"; then ok; else fail "TLS direct: CA not passed on: $(cat "$l/out") $(cat "$l/err")"; fi
    if grep -q 'Proxy' "$l/err"; then fail "TLS direct: asked for a proxy: $(cat "$l/err")"; else ok; fi

    # unzip missing: installed via apt with a proxy file (0600), credentials not in the argument list, file removed afterwards
    fresh; rm -f "$l/bin/unzip"
    PI_UNZIP="$l/bin/unzip" LOADER_CURL_MODE=blocked loader_run --proxy http://user:secret@proxy.corp.example:3128
    gleich "unzip via apt: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$l/err" >&2
    if grep -q '^APT -c .* install' "$l/apt.log" && grep -q '^APT -c .* update' "$l/apt.log"; then ok; else fail "apt: update/install missing: $(cat "$l/apt.log")"; fi
    if grep '^APT' "$l/apt.log" | grep -q secret; then fail "apt: password in the argument list"; else ok; fi
    if grep -q 'Acquire::https::Proxy "http://user:secret@proxy.corp.example:3128"' "$l/apt.log"; then ok; else fail "apt: proxy not in the configuration"; fi
    if grep -q '^KONF 600$' "$l/apt.log"; then ok; else fail "apt: configuration not 0600"; fi
    if [ -e "$(tail -n 1 "$l/apt.log.konf")" ]; then fail "apt: configuration not removed"; else ok; fi
    rm -f "$l/bin/unzip"

    # Download address reachable directly, apt sources and Docker Hub not: all addresses are checked before the first
    # download (without a terminal abort with the list; no feed, no zip, no archive, no apt-get) ...
    # dl_anfragen: requests to the feed or the download folder in the curl log
    dl_anfragen() { grep -cE 'ARGV .*(/updates/pakt/update.json|/download/)' "$l/curl.log"; }
    fresh; PI_UNZIP="$l/bin/unzip" LOADER_CURL_MODE=base_only loader_run --domain pakt.example.com
    if [ "$rc" -ne 0 ]; then ok; else fail "base only without terminal: exit 0"; fi
    if grep -q 'registry-1.docker.io' "$l/err" && grep -q 'deb.debian.org' "$l/err" && grep -q 'von Ihrer IT freigeben' "$l/err"; then ok; else fail "base only without terminal: list missing: $(cat "$l/err")"; fi
    gleich "base only without terminal: no download" 0 "$(dl_anfragen)"
    gleich "base only without terminal: no apt-get" "" "$(cat "$l/apt.log")"
    if [ -e "$target/deploy" ] || [ -e "$dl" ]; then fail "base only without terminal: loaded or unpacked anyway"; else ok; fi
    # ... also with unzip present (the loader always checks Docker Hub and the apt sources)
    fresh; LOADER_CURL_MODE=base_only loader_run --domain pakt.example.com
    if [ "$rc" -ne 0 ]; then ok; else fail "base only with unzip: exit 0"; fi
    if grep -q 'registry-1.docker.io' "$l/curl.log" && grep -q 'registry-1.docker.io' "$l/err"; then ok; else fail "base only with unzip: Docker Hub not checked in the loader: $(cat "$l/err")"; fi
    gleich "base only with unzip: no download" 0 "$(dl_anfragen)"
    # ... with a terminal the proxy question before the first download; download, apt-get and the setup get the proxy
    rm -f "$l/bin/unzip"
    fresh; PI_UNZIP="$l/bin/unzip" LOADER_ANSWERS='http://proxy.corp.example:3128\n' LOADER_CURL_MODE=base_only loader_run --domain pakt.example.com
    gleich "base only with terminal: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$l/err" >&2
    if grep -q 'Acquire::https::Proxy "http://proxy.corp.example:3128"' "$l/apt.log"; then ok; else fail "base only with terminal: apt without proxy: $(cat "$l/apt.log")"; fi
    if grep -q '^PROXYENV=http://proxy.corp.example:3128$' "$l/out"; then ok; else fail "base only with terminal: proxy not passed on: $(cat "$l/out")"; fi
    if grep -q '^PROXY http://proxy.corp.example:3128$' "$l/curl.log"; then ok; else fail "base only with terminal: check not via the proxy"; fi
    # Order: the first request to feed/download comes after the last check of Docker Hub
    local last_check first_dl
    last_check="$(grep -n 'registry-1.docker.io' "$l/curl.log" | tail -n 1 | cut -d: -f1)"
    first_dl="$(grep -nE 'ARGV .*(/updates/pakt/update.json|/download/)' "$l/curl.log" | head -n 1 | cut -d: -f1)"
    if [ -n "$last_check" ] && [ -n "$first_dl" ] && [ "$last_check" -lt "$first_dl" ]; then ok; else fail "base only with terminal: download before the preliminary check ($last_check/$first_dl)"; fi
    rm -f "$l/bin/unzip"
    # Internal mirror (apt-cacher-ng) reachable directly, everything else only via the proxy: apt gets DIRECT for the mirror
    printf 'deb http://aptcache.corp.example:3142/debian trixie main\n' > "$l/apt/sources.list"
    fresh; PI_UNZIP="$l/bin/unzip" LOADER_DIRECT="aptcache.corp.example:3142" LOADER_ANSWERS='http://proxy.corp.example:3128\n' LOADER_CURL_MODE=base_only loader_run --domain pakt.example.com
    gleich "mirror direct: exit" 0 "$rc"
    [ "$rc" = 0 ] || sed 's/^/    /' "$l/err" >&2
    if grep -q '^ARGV .*--noproxy .*http://aptcache.corp.example:3142/$' "$l/curl.log"; then ok; else fail "mirror direct: not checked directly via http with port"; fi
    # apt.log contains the configuration per apt-get call (update, install)
    gleich "mirror direct: DIRECT http" "$(grep -c '^KONF' "$l/apt.log")" "$(grep -cx 'Acquire::http::Proxy::aptcache.corp.example "DIRECT";' "$l/apt.log")"
    gleich "mirror direct: DIRECT https" "$(grep -c '^KONF' "$l/apt.log")" "$(grep -cx 'Acquire::https::Proxy::aptcache.corp.example "DIRECT";' "$l/apt.log")"
    if [ "$(grep -c '^KONF' "$l/apt.log")" -ge 1 ]; then ok; else fail "mirror direct: apt-get not called"; fi
    gleich "mirror direct: no DIRECT for deb.debian.org" 0 "$(grep -c 'deb.debian.org.*DIRECT' "$l/apt.log")"
    rm -f "$l/apt/sources.list" "$l/bin/unzip"

    fresh
    PI_UNZIP="$l/bin/unzip" PI_APT_GET="$l/bin/apt-fail" loader_run
    if [ "$rc" -ne 0 ] && [ ! -e "$target" ]; then ok; else fail "unzip without apt: not aborted"; fi
    kill "$SERVER_PID" 2>/dev/null; wait "$SERVER_PID" 2>/dev/null; SERVER_PID=
}

sections=("$@")
[ "${#sections[@]}" -gt 0 ] || sections=(lib compose setup age network loader)
for a in "${sections[@]}"; do
    if declare -F "section_$a" >/dev/null; then "section_$a"; else echo "Unknown section: $a" >&2; exit 2; fi
done

echo "$passed passed, $failed failed"
[ "$failed" -eq 0 ]
