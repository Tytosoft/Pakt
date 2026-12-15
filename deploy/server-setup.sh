#!/usr/bin/env bash
# Turns a server (Debian 12/13 or Ubuntu 22.04/24.04) into a Pakt instance: careful on an internal network, hardened
# as before on a publicly reachable server.
# Runs as root on the server, inside the unpacked installation package (pakt-deploy-<version>.zip); usually started by
# pakt-installer.sh. With a terminal it asks for everything not given as an option (default in [ ], Enter accepts it);
# without a terminal the options and the previous defaults apply (public server, Let's Encrypt, port 443).
#
#   deploy/server-setup.sh --domain pakt.example.com --backup-key age1… --archive pakt-1.0.0-amd64.tar
#
#   --location intranet|internet   internal network (firewall, SSH and time zone stay as they are) or publicly reachable
#                        server (hardening: firewall only SSH port/80/443, fail2ban, SSH keys); stored as PAKT_ORT in
#                        deploy/.env; without a terminal the default is the location from deploy/.env, else internet
#   --domain NAME        FQDN of the instance (DNS must point to the server; no IP address)
#   --tls internal|custom|letsencrypt   internal CA (Caddy), own certificate or Let's Encrypt (default on the internet)
#   --tls-internal         old name for --tls internal
#   --certificate FILE --cert-key FILE   certificate chain and private key (PEM) for --tls custom
#   --port N             HTTPS port (default 443; a publicly reachable server always uses 443)
#   --backup-key AGE     public age key for the encrypted backups
#   --backup-key-generate   create a key pair (terminal only)
#   --ssh-key "ssh-…"    public SSH key; afterwards only key-based login (--location internet only)
#   --updates yes|no    upgrade packages now (default yes)
#   --auto-updates yes|no   automatic security updates (unattended-upgrades, daily); default: internet yes when
#                        upgrading or rebooting (as before), intranet no (there only with consent)
#   --auto-restart yes|no   reboot at 04:30 after security updates when required (default: internet yes, intranet
#                        nein); yes implies automatic security updates
#   --proxy URL          outbound HTTP(S) proxy (http://[user:password@]host:port); --proxy-ca FILE: CA of the TLS
#                        inspection (PEM). Before asking anything the script checks whether apt sources and Docker Hub
#                        are reachable; otherwise it asks for a proxy (without a terminal: abort with the list)
#   (environment PAKT_INSTALLER_PROXY: proxy from the loader, like --proxy, without credentials in the argument list)
#   --lang en|de         language (default English; German also with the environment variable PAKT_LANG=de)
#   --yes          no confirmation before the start (unattended; plain output without colours)
#   --dry-run        only ask and check, then print the decisions as KEY=value
#                        (location tls domain port http_publish port_suffix updates auto_updates auto_restart firewall
#                        ssh docker backup proxy lang); changes nothing, does not need root
#   --archive FILE        images from the download (pakt-<version>-<amd64|arm64>.tar, signature .sig next to it)
#   --image NAME         instead, ready-made images from a registry (e.g. ghcr.io/example/pakt);
#                        without either: build from source (source tree only, for development and tests)
#   --version X.Y.Z      version of the images (only with --image)
#   --registry-user NAME login to the registry (private repository, e.g. ghcr.io); the token (read-only, on GitHub
#                        "read:packages") comes as the first line on stdin, never as an argument
#   --source DIR         unpacked installation package (or source tree) on the server (default: /opt/pakt)
#   --rclone FILE        rclone.conf for copying the backup to a second target, together with --rclone-target remote:path
#   --no-firewall      leave the firewall alone (e.g. in a test container)
#
# Output: on a terminal with colours, a progress bar per step and a spinner for long commands (their output goes to
# /var/log/pakt-installer.log, shown on failure); plain one-line messages in logs and pipes, with NO_COLOR, TERM=dumb
# or --yes. PAKT_PROGRESS_OFFSET (set by the loader): steps already done, the counter continues from there.
#
# What it does (every step can be repeated safely; an existing deploy/.env provides the defaults):
#   1. update the system; automatic security updates only if wanted (internal network: only with consent), with a
#      nightly reboot only if wanted
#   2. public: harden SSH (only with --ssh-key), firewall inbound only the SSH ports from "sshd -T" (else 22),
#      80 and 443 (existing ufw rules stay, no reset), fail2ban;
#      internal network: only add a rule for the HTTPS port if ufw is active
#   3. Docker Engine from Docker's repositories (an existing Docker with Compose is used)
#   4. deploy/.env with random passwords (kept on repetition), start Pakt
#   5. wait until Pakt is healthy; show the access details for the operator
#
# Test only: PI_ROOT=DIR (≠ /) puts all system paths below it and skips the root check;
# PI_CURL instead of curl for the connectivity check, PI_APT_DIR instead of /etc/apt (package sources);
# PAKT_TEST_BIS=env ends after writing deploy/.env (exit 0), PAKT_TEST_BIS=key after writing
# BACKUP_AGE_RECIPIENT, before "docker compose up" (exit 0); PAKT_TTY_AUS: file for the key box
# (with PAKT_TTY otherwise /dev/null); PAKT_OS_RELEASE instead of /etc/os-release;
# PI_SS, PI_DOCKER instead of ss, docker; PAKT_TTY instead of /dev/tty (answers from a file, forces terminal output).
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
# shellcheck source-path=SCRIPTDIR source=installer-lib.sh
. "$(dirname "${BASH_SOURCE[0]}")/installer-lib.sh"

# Set the language before reading the options, so that their error messages already match.
vorher=""
for a in "$@"; do [ "$vorher" != --lang ] || pi_language "$a"; vorher="$a"; done

# Status lines: info/ok/warn on stdout (part of the installation log), note on stderr (configuration phase, where
# stdout of --dry-run must contain only KEY=value)
info() { pi_info "$@"; }
ok() { pi_ok "$@"; }
warn() { pi_warn "$@"; }
note() { pi_warn "$@" >&2; }
fail() { pi_error_line "$(t error "$(t "$@")")"; exit 1; }
value_wrong() { printf '%s\n' "$(t error "$(t option_value "$1" "$2")")" >&2; exit 2; }
# value_off OPTION VALUE ALLOWED…
value_off() {
    local s="$1" w="$2" e
    shift 2
    for e in "$@"; do [ "$w" != "$e" ] || return 0; done
    value_wrong "$s" "$w"
}
docker() { command "${PI_DOCKER:-docker}" "$@"; }

domain="" backup_key="" backup_generate="" ssh_key="" image="" version="" archive="" source="" rclone="" rclone_target=""
location="" tls="" certificate="" key="" port="" updates="" auto_updates="" auto_restart="" without_firewall="" assume_yes="" dry_run=""
proxy="" proxy_ca="" registry_user="" registry_token=""
while [ $# -gt 0 ]; do
    case "$1" in
        --domain) domain="${2:?}"; shift ;;
        --backup-key) backup_key="${2:?}"; shift ;;
        --backup-key-generate) backup_generate=1 ;;
        --ssh-key) ssh_key="${2:?}"; shift ;;
        --image) image="${2:?}"; shift ;;
        --archive) archive="${2:?}"; shift ;;
        --version) version="${2:?}"; shift ;;
        --registry-user) registry_user="${2:?}"; shift ;;
        --source) source="${2:?}"; shift ;;
        --rclone) rclone="${2:?}"; shift ;;
        --rclone-target) rclone_target="${2:?}"; shift ;;
        --location) value_off --location "${2:?}" intranet internet; location="$2"; shift ;;
        --tls) value_off --tls "${2:?}" internal custom letsencrypt; tls="$2"; shift ;;
        --tls-internal) tls=internal ;;
        --certificate) certificate="${2:?}"; shift ;;
        --cert-key) key="${2:?}"; shift ;;
        --port) port="${2:?}"; pi_port_ok "$port" 2>/dev/null || value_wrong --port "$port"; shift ;;
        --updates) value_off --updates "${2:?}" yes no; updates="$2"; shift ;;
        --auto-updates) value_off --auto-updates "${2:?}" yes no; auto_updates="$2"; shift ;;
        --auto-restart) value_off --auto-restart "${2:?}" yes no; auto_restart="$2"; shift ;;
        --lang) value_off --lang "${2:?}" de en; shift ;;
        --proxy) proxy="${2:?}"; pi_proxy_ok "$proxy" 2>/dev/null || value_wrong --proxy "$(pi_proxy_maske "$proxy")"; shift ;;
        --proxy-ca) proxy_ca="${2:?}"; shift ;;
        --yes) assume_yes=1 ;;
        --dry-run) dry_run=1 ;;
        --no-firewall) without_firewall=1 ;;
        -h|--help) sed -n '2,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) printf '%s\n' "$(t option_unknown "$1")" >&2; exit 2 ;;
    esac
    shift
done

# Proxy from the loader via the environment (credentials stay out of the argument list); --proxy takes precedence.
# Removed right away so that child processes (docker compose, apt) do not inherit it.
if [ -n "${PAKT_INSTALLER_PROXY:-}" ] && [ -z "$proxy" ]; then
    proxy="$PAKT_INSTALLER_PROXY"
    pi_proxy_ok "$proxy" 2>/dev/null || value_wrong PAKT_INSTALLER_PROXY "$(pi_proxy_maske "$proxy")"
fi
unset PAKT_INSTALLER_PROXY

# Test run without root: all system paths below PI_ROOT
R=""
if [ -n "${PI_ROOT:-}" ] && [ "$PI_ROOT" != / ]; then R="${PI_ROOT%/}"; fi
[ -n "$source" ] || source="$R/opt/pakt"

# Output mode, installer log and the step counter (continues after the loader's steps)
pi_ui_init ${assume_yes:+plain}
PI_LOG="$R/var/log/pakt-installer.log"
step_offset="${PAKT_PROGRESS_OFFSET:-0}"
[[ "$step_offset" =~ ^[0-9]{1,2}$ ]] || step_offset=0
unset PAKT_PROGRESS_OFFSET
pi_steps "$step_offset" $((step_offset + PI_SETUP_STEPS))
held=()
end() {
    docker_packages_release
    pi_ui_end
}
trap end EXIT
trap 'printf "\n" >&2; exit 130' INT TERM

# ---------------------------------------------------------------- Check options
switch_check() {
    if [ -z "$R" ] && [ -z "$dry_run" ]; then [ "$(id -u)" = 0 ] || fail root_needed; fi
    [ -z "$domain" ] || pi_fqdn_ok "$domain" 2>/dev/null || fail domain_missing
    [ -z "$backup_key" ] || pi_age_ok "$backup_key" 2>/dev/null || fail backup_key_missing
    [ -z "$backup_key" ] || [ -z "$backup_generate" ] || fail backup_key_doppelt
    [ -z "$ssh_key" ] || ssh_key_ok "$ssh_key" 2>/dev/null || fail ssh_invalid
    [ -z "$ssh_key" ] || [ "$location" != intranet ] || fail ssh_only_internet
    [ "$auto_updates" != no ] || [ "$auto_restart" != yes ] || fail auto_restart_without_updates
    [ -z "$image" ] || [[ "$image" =~ ^[a-z0-9./_-]+$ ]] || fail image_chars
    [ -z "$image" ] || [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail version_missing
    [ -z "$registry_user" ] || [ -n "$image" ] || fail registry_without_image
    [ -z "$registry_user" ] || [[ "$registry_user" =~ ^[A-Za-z0-9._-]+$ ]] || fail registry_chars
    if [ -n "$registry_user" ]; then
        IFS= read -r registry_token || true
        [ -n "$registry_token" ] || fail registry_token_missing
    fi
    [ -z "$rclone" ] || { [ -f "$rclone" ] && [ -n "$rclone_target" ]; } || fail rclone_invalid
    [ -f "$source/deploy/compose.yaml" ] || fail compose_missing "$source" "$source"
    [ -z "$archive" ] || [ -z "$image" ] || fail archive_oder_image
    if [ -n "$archive" ]; then
        [ -f "$archive" ] || fail archive_file_missing "$archive"
        archive="$(cd "$(dirname "$archive")" && pwd)/$(basename "$archive")"
        version="$(basename "$archive" | sed -n 's/^pakt-\([0-9][0-9.]*[0-9]\(-[0-9A-Za-z.]*\)\{0,1\}\)-\(amd64\|arm64\)\.tar$/\1/p')"
        [[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail archive_name
    fi
    [ -n "$archive" ] || [ -n "$image" ] || [ -f "$source/deploy/Dockerfile" ] || fail archive_missing
    if [ -n "$proxy_ca" ]; then
        { [ -r "$proxy_ca" ] && openssl x509 -in "$proxy_ca" -noout 2>/dev/null; } || fail ca_invalid "$proxy_ca"
        proxy_ca="$(realpath -m -- "$proxy_ca")"
    fi
    if [ -n "$certificate$key" ]; then
        [ -n "$tls" ] || tls=custom
        [ "$tls" = custom ] || fail certificate_without_custom
    fi
    # shellcheck source=/dev/null
    . "${PAKT_OS_RELEASE:-/etc/os-release}"
    case "${ID:-}" in debian|ubuntu) ;; *) fail os_not_supported "${PRETTY_NAME:-?}" ;; esac
}

ssh_key_ok() {
    [ -z "${1:-}" ] && return 0
    [[ "$1" =~ ^(ssh-ed25519|ssh-rsa|ecdsa-sha2-nistp[0-9]+|sk-ssh-ed25519@openssh.com)\ [A-Za-z0-9+/=]+ ]] && return 0
    pi_message ssh_invalid
    return 1
}

# Defaults from an existing deploy/.env (repeated run): valid values only
env_file="$source/deploy/.env"
env_location="" env_domain="" env_port="" env_tls="" env_proxy="" env_ca="" env_backup=""
defaults_lesen() {
    [ -f "$env_file" ] || return 0
    env_domain="$(pi_env_value "$env_file" PAKT_DOMAIN)"
    pi_fqdn_ok "$env_domain" 2>/dev/null || env_domain=""
    env_port="$(pi_env_value "$env_file" PAKT_HTTPS_PORT)"
    pi_port_ok "$env_port" 2>/dev/null || env_port=""
    case "$(pi_env_value "$env_file" PAKT_TLS)" in
        "tls internal") env_tls=internal ;;
        "tls /tls/"*) env_tls=custom ;;
    esac
    env_proxy="$(pi_env_value "$env_file" PAKT_PROXY)"
    pi_proxy_ok "$env_proxy" 2>/dev/null || env_proxy=""
    # Proxy CA of the previous installation (repeated run)
    if [ -n "$(pi_env_value "$env_file" PAKT_SSL_CERT_FILE)" ] && openssl x509 -in "$source/deploy/tls/proxy-ca.pem" -noout 2>/dev/null; then
        env_ca="$source/deploy/tls/proxy-ca.pem"
    fi
    env_backup="$(pi_env_value "$env_file" BACKUP_AGE_RECIPIENT)"
    pi_age_ok "$env_backup" 2>/dev/null || env_backup=""
    # Location: stored, otherwise (older .env) derived: internal CA, own certificate or port ≠ 443 → internal network
    env_location="$(pi_env_value "$env_file" PAKT_ORT)"
    case "$env_location" in
        intranet|internet) ;;
        *)
            if [ -n "$env_tls" ] || { [ -n "$env_port" ] && [ "$env_port" != 443 ]; }; then env_location=intranet; else env_location=internet; fi
            ;;
    esac
}

# Header (only when started directly; after the loader its header is already on screen), then the first step
header_print() {
    local v="${version:-$(pi_env_value "$source/deploy/.env.example" PAKT_VERSION)}" arch cpu ram
    arch="$(dpkg --print-architecture 2>/dev/null || uname -m)"
    cpu="$(nproc 2>/dev/null || echo '?')"
    ram="$(awk '/MemTotal/ {printf "%d", $2 / 1048576 + 0.5}' /proc/meminfo 2>/dev/null || true)"
    [ "$step_offset" != 0 ] || pi_header "$(t header_title "${v:-?}")" "$(t header_tagline)"
    pi_step s_konfiguration
    pi_info header_system "${v:-?}" "${ID^} ${VERSION_ID:-}" "$arch" "$cpu" "${ram:-?}" >&2
}

# ---------------------------------------------------------------- Ports
# If the running Pakt instance itself holds the port (repeated run), it counts as free.
own_port() {
    [ -f "$env_file" ] || return 1
    [ -n "$(docker ps -q --filter label=com.docker.compose.project=pakt --filter label=com.docker.compose.service=caddy 2>/dev/null)" ] || return 1
    [ "$1" = "${env_port:-443}" ] && return 0
    [ "$1" = 80 ] && [ "$(pi_env_value "$env_file" PAKT_HTTP_PUBLISH)" != 127.0.0.1:0 ]
}
# busy_by N: exit 0 if another process holds N; prints its name
busy_by() {
    local name
    name="$(pi_port_busy "$1")" || return 1
    ! own_port "$1" || return 1
    printf '%s' "${name:-$(t prozess_unknown)}"
}
port_free_ok() {
    pi_port_ok "$1" || return 1
    if busy_by "$1" >/dev/null; then pi_message port_taken "$1"; return 1; fi
}

# ---------------------------------------------------------------- Questions and decisions
location_determine() {
    [ -z "$location" ] || return 0
    if [ -z "$interactive" ]; then
        # Without a terminal: location of the existing installation, otherwise public as before
        location="${env_location:-internet}"
    else
        local w default=1
        [ "$env_location" != internet ] || default=2
        pi_choice w "$(t title_environment)" "$default" "$(t environment_lan)" "$(t environment_internet)"
        if [ "$w" = "$(t environment_internet)" ]; then location=internet; else location=intranet; fi
    fi
    [ -z "$ssh_key" ] || [ "$location" != intranet ] || fail ssh_only_internet
}

domain_determine() {
    [ -z "$domain" ] || return 0
    if [ -z "$interactive" ]; then
        domain="$env_domain"
        [ -n "$domain" ] || fail domain_missing
        return 0
    fi
    pi_title "$(t ask_fqdn)"
    printf '      %s%s%s\n' "$PI_C_DIM" "$(t fqdn_note)" "$PI_C_RESET" >&2
    pi_ask domain "      $(t z_fqdn)" "$env_domain" pi_fqdn_ok
}

tls_determine() {
    if [ -z "$tls" ]; then
        if [ "$location" = internet ]; then
            tls=letsencrypt
        elif [ -z "$interactive" ]; then
            tls="${env_tls:-internal}"
        else
            local w default=1
            [ "$env_tls" != custom ] || default=2
            pi_choice w "$(t title_tls)" "$default" "$(t tls_internal)" "$(t tls_custom)"
            if [ "$w" = "$(t tls_custom)" ]; then tls=custom; else tls=internal; fi
        fi
    fi
    if [ "$tls" = letsencrypt ] && [ -n "$interactive" ]; then echo >&2; note tls_letsencrypt_note; fi
    [ "$tls" != custom ] || certificate_determine
}

pem_certificate_ok() {
    [ -r "$1" ] && openssl x509 -in "$1" -noout 2>/dev/null && return 0
    pi_message pem_unreadable "$1"
    return 1
}
pem_key_fits() { pi_pem_pair_ok "$certificate" "$1"; }

certificate_determine() {
    local vz="$source/deploy/tls/pakt.crt" vs="$source/deploy/tls/pakt.key"
    [ -f "$vz" ] || vz=""
    [ -f "$vs" ] || vs=""
    if [ -n "$interactive" ]; then
        [ -z "$certificate" ] || pem_certificate_ok "$certificate" || exit 1
        [ -n "$certificate" ] || pi_ask certificate "      $(t ask_certificate)" "$vz" pem_certificate_ok
        [ -n "$key" ] || pi_ask key "      $(t ask_key)" "$vs" pem_key_fits
    fi
    certificate="${certificate:-$vz}" key="${key:-$vs}"
    { [ -n "$certificate" ] && [ -n "$key" ]; } || fail tls_custom_files
    pi_pem_pair_ok "$certificate" "$key" || exit 1
    certificate="$(realpath -m -- "$certificate")" key="$(realpath -m -- "$key")"
    # Name missing from the SAN: warning only (pi_pem_name_ok prints it)
    if pi_pem_name_ok "$certificate" "$domain"; then pi_ok pem_ok "$domain" >&2; fi
}

port_determine() {
    local name
    if [ "$location" = internet ]; then
        [ -z "$port" ] || [ "$port" = 443 ] || fail port_internet
        port=443
        if name="$(busy_by 443)"; then fail port_busy_fixed 443 "$name"; fi
    elif [ -n "$port" ] || [ -z "$interactive" ]; then
        port="${port:-${env_port:-443}}"
        if name="$(busy_by "$port")"; then fail port_busy_fixed "$port" "$name"; fi
    else
        local default="${env_port:-443}"
        pi_title "$(t title_port)"
        if name="$(busy_by "$default")"; then
            printf '      %s\n' "$(t port_busy "$default" "$name")" >&2
            default="$(pi_port_suggestion)" || exit 1
        fi
        pi_ask port "      $(t z_port)" "$default" port_free_ok
    fi
    # Publish port 80 only if HTTPS is on 443 (redirect) and 80 is free
    local port80_owner=""
    if [ "$port" = 443 ] && ! port80_owner="$(busy_by 80)"; then http_publish=80; else http_publish=127.0.0.1:0; fi
    # Publicly reachable server: Let's Encrypt also works without port 80 (TLS-ALPN), only the redirect is missing
    if [ "$location" = internet ] && [ -n "$port80_owner" ]; then note http_redirect_off "$port80_owner"; fi
    if [ "$port" = 443 ]; then port_suffix=""; else port_suffix=":$port"; fi
}

# ---------------------------------------------------------------- Outbound connections
# The proxy counts as required as soon as it is set (option, .env or answer); then it is configured everywhere.
docker_restart=""
network_targets=() network_missing=() network_only_tls=1 apt_direct=()
proxy_empty_ok() { [ -z "$1" ] || pi_proxy_ok "$1"; }
ca_empty_ok() { [ -z "$1" ] || pem_certificate_ok "$1"; }

# network_check PROXY CA: print the ✓/✗ list; fills network_missing, network_only_tls (1 if all failures are certificate
# errors) and apt_direct (apt sources reachable directly despite the proxy: DIRECT in the apt configuration)
network_check() {
    pi_network_check "$1" "$2" "${network_targets[@]}"
    network_missing=("${PI_NETWORK_MISSING[@]}") network_only_tls="$PI_NETWORK_ONLY_TLS" apt_direct=("${PI_NETWORK_DIRECT[@]}")
    pi_network_list
}

# If Docker is already running, the drop-in needs a restart; if other containers are running, the operator decides
# (the restart only happens after the start).
docker_restart_resolve() {
    local answer needed="" ids=() no_restart
    docker_restart=""
    [ "$docker_kind" = present ] || return 0
    [ -z "$proxy" ] || pi_docker_dropin_current "$proxy" || needed=1
    [ -z "$proxy_ca" ] || pi_ca_current "$proxy_ca" || needed=1
    [ -n "$needed" ] || return 0
    docker ps -q >/dev/null 2>&1 || return 0
    mapfile -t ids < <(docker ps -q 2>/dev/null || true)
    if [ "${#ids[@]}" -eq 0 ] || [ -z "${ids[0]}" ]; then docker_restart=yes; return 0; fi
    [ -n "$interactive" ] || fail docker_restart_needed
    # Only containers with the restart policy always/unless-stopped come back on their own
    no_restart="$(docker inspect -f '{{.Name}} {{.HostConfig.RestartPolicy.Name}}' "${ids[@]}" 2>/dev/null \
        | awk '$2 != "always" && $2 != "unless-stopped" {sub(/^\//, "", $1); printf "%s%s", (n++ ? ", " : ""), $1}' || true)"
    [ -z "$no_restart" ] || note docker_without_restart "$no_restart"
    pi_yes_no answer "      $(t ask_docker_restart)" n
    [ "$answer" = yes ] || fail docker_restart_needed
    docker_restart=yes
}

# Default for the proxy question: environment, otherwise empty
proxy_default() {
    local v="${https_proxy:-${HTTPS_PROXY:-}}"
    pi_proxy_ok "$v" 2>/dev/null || v=""
    printf '%s' "$v"
}

# Without curl or the certificate store every target would look unreachable
network_tools_present() { command -v "${PI_CURL:-curl}" >/dev/null 2>&1 && [ -f "$R/etc/ssl/certs/ca-certificates.crt" ]; }

network_determine() {
    local default
    pi_title "$(t title_network)"
    if ! network_tools_present; then
        note network_skipped
        if [ -n "$interactive" ] && [ -z "$proxy" ]; then
            default="$(proxy_default)"
            pi_ask proxy "      $(t ask_proxy)" "$default" proxy_empty_ok "$(pi_proxy_maske "$default")"
        fi
        docker_restart_resolve
        return 0
    fi
    mapfile -t network_targets < <(pi_targets_determine "$([ "$docker_kind" != installieren ] || echo 1)" "$image")
    network_check "$proxy" "$proxy_ca"
    if [ "${#network_missing[@]}" -gt 0 ]; then
        [ -n "$interactive" ] || fail targets_release
        note targets_release
        # Like the loader: if there are only certificate errors without a proxy (transparent TLS inspection), ask
        # for the CA right away.
        if [ "$network_only_tls" = 0 ] && [ -z "$proxy" ]; then
            default="$(proxy_default)"
            pi_ask proxy "      $(t ask_proxy)" "$default" proxy_empty_ok "$(pi_proxy_maske "$default")"
            [ -n "$proxy" ] || exit 1
            network_check "$proxy" "$proxy_ca"
        fi
        if [ "${#network_missing[@]}" -gt 0 ] && [ "$network_only_tls" = 1 ] && [ -z "$proxy_ca" ]; then
            pi_ask proxy_ca "      $(t ask_ca)" "" ca_empty_ok
            if [ -n "$proxy_ca" ]; then
                proxy_ca="$(realpath -m -- "$proxy_ca")"
                network_check "$proxy" "$proxy_ca"
            fi
        fi
        [ "${#network_missing[@]}" -eq 0 ] || exit 1
    fi
    docker_restart_resolve
}

backup_determine() {
    if [ -n "$backup_key" ]; then backup=given; return 0; fi
    if [ -n "$backup_generate" ]; then
        # An existing key is never replaced (older backups stay readable).
        if [ -n "$env_backup" ]; then
            info age_already_present "${env_backup:0:12}"
            backup=present backup_key="$env_backup"
            return 0
        fi
        [ -n "$interactive" ] || fail age_without_terminal
        backup=generate
        return 0
    fi
    if [ -z "$interactive" ]; then
        [ -n "$env_backup" ] || fail backup_key_missing
        backup=present backup_key="$env_backup"
        return 0
    fi
    local w
    # An existing key is never replaced (older backups stay readable).
    if [ -n "$env_backup" ]; then
        pi_choice w "$(t title_age)" 1 "$(t age_keep "${env_backup:0:12}…")" "$(t age_present)"
        if [ "$w" != "$(t age_present)" ]; then backup=present backup_key="$env_backup"; return 0; fi
    else
        pi_choice w "$(t title_age)" 1 "$(t age_new)" "$(t age_present)"
        if [ "$w" != "$(t age_present)" ]; then backup=generate; return 0; fi
    fi
    pi_ask backup_key "      $(t ask_age_key)" "" pi_age_ok
    backup=given
}

# Maintenance: updates (upgrade now), auto_updates (unattended-upgrades daily), auto_restart (reboot at 04:30)
maintenance_determine() {
    [ -z "$interactive" ] || pi_title "$(t title_maintenance)"
    if [ -z "$updates" ]; then
        if [ -n "$interactive" ]; then pi_yes_no updates "      $(t ask_updates)" j; else updates=yes; fi
    fi
    # An automatic reboot requires the automatic security updates (consent to both).
    [ -n "$auto_updates" ] || [ "$auto_restart" != yes ] || auto_updates=yes
    if [ "$location" = internet ]; then
        # Publicly reachable server as before: no separate question; security updates when upgrading or rebooting.
        if [ -z "$auto_restart" ]; then
            if [ "$auto_updates" = no ]; then
                auto_restart=no
            elif [ -n "$interactive" ]; then
                pi_yes_no auto_restart "      $(t ask_restart)" j
            else
                auto_restart=yes
            fi
        fi
        if [ -z "$auto_updates" ]; then
            if [ "$updates" = yes ] || [ "$auto_restart" = yes ]; then auto_updates=yes; else auto_updates=no; fi
        fi
        if [ -n "$interactive" ] && [ -z "$ssh_key" ]; then pi_ask ssh_key "      $(t ask_ssh)" "" ssh_key_ok; fi
    else
        # Internal network: only with explicit consent; ask about the reboot only once consent is given.
        if [ -z "$auto_updates" ]; then
            if [ -n "$interactive" ]; then pi_yes_no auto_updates "      $(t ask_auto_updates)" n; else auto_updates=no; fi
        fi
        if [ -z "$auto_restart" ]; then
            if [ "$auto_updates" = yes ] && [ -n "$interactive" ]; then
                pi_yes_no auto_restart "      $(t ask_restart)" n
            else
                auto_restart=no
            fi
        fi
    fi
    if [ -n "$ssh_key" ]; then ssh=key; else ssh=unchanged; fi
}

firewall_determine() {
    if [ -n "$without_firewall" ]; then
        firewall=off
    elif [ "$location" = internet ]; then
        firewall=harden
    elif command -v ufw >/dev/null && [[ "$(LC_ALL=C ufw status 2>/dev/null)" == *"Status: active"* ]]; then
        # Internal network: an active ufw only gets one more rule, an inactive one is never switched on.
        firewall=add
    else
        firewall=off
    fi
}

docker_determine() {
    # type -P: only programs in PATH, not the docker() function above
    if ! type -P "${PI_DOCKER:-docker}" >/dev/null; then
        docker_kind=installieren
    elif docker compose version >/dev/null 2>&1; then
        docker_kind=present
    else
        # Never install docker-ce over an existing Docker from the distribution's repositories.
        fail docker_without_compose
    fi
}

# ssh_ports: TCP ports sshd listens on (from "sshd -T": Port and ListenAddress), one per line; 22 if unknown.
ssh_ports() {
    local p
    p="$(sshd -T 2>/dev/null | awk '$1 == "port" {print $2} $1 == "listenaddress" {n = split($2, a, ":"); if (n > 1) print a[n]}' \
        | grep -E '^[0-9]{1,5}$' | sort -un)"
    printf '%s\n' "${p:-22}"
}
# ssh_ports_text: the same as "22" or "22, 2222"
ssh_ports_text() {
    local p list=""
    for p in $(ssh_ports); do list+="${list:+, }$p"; done
    printf '%s' "$list"
}

# line LABEL VALUE: one row of the summary (stderr)
line() { printf '  %s%-13s%s %s\n' "$PI_C_DIM" "$1" "$PI_C_RESET" "$2" >&2; }
summary() {
    local environment=lan zv_backup zv_firewall zv_proxy
    [ "$location" != internet ] || environment=internet
    case "$backup" in
        generate) zv_backup="$(t zv_backup_new)" ;;
        given) zv_backup="$(t zv_backup_present)" ;;
        *) zv_backup="$(t zv_backup_keep)" ;;
    esac
    case "$firewall" in
        harden) zv_firewall="$(t zv_firewall_harden "$(ssh_ports_text)")" ;;
        add) zv_firewall="$(t zv_firewall_ufw "$port")" ;;
        *) zv_firewall="$(t zv_firewall_unchanged)" ;;
    esac
    zv_proxy="$(pi_proxy_maske "${proxy:-$(t zv_proxy_direct)}")"
    [ -z "$proxy_ca" ] || zv_proxy+=" + CA"
    pi_title "$(t summary)"
    line "$(t z_environment)" "$(t "zv_environment_$environment")"
    line "$(t z_fqdn)" "$domain$port_suffix"
    line "$(t z_tls)" "$(t "zv_tls_$tls")"
    line "$(t z_proxy)" "$zv_proxy"
    line "$(t z_backup)" "$zv_backup"
    line "$(t z_firewall)" "$zv_firewall"
    local zv_upgrade=zv_upgrade_no zv_uu=zv_uu_off
    [ "$updates" != yes ] || zv_upgrade=zv_upgrade_yes
    if [ "$auto_updates" = yes ]; then
        if [ "$auto_restart" = yes ]; then zv_uu=zv_uu_restart; else zv_uu=zv_uu_without; fi
    fi
    line "$(t z_maintenance)" "$(t "$zv_upgrade"), $(t "$zv_uu")"
    if [ "$location" = internet ]; then line "$(t z_ssh)" "$(t "zv_ssh_$ssh")"; fi
    if [ "$docker_restart" = yes ]; then line "$(t z_docker)" "$(t zv_docker_restart)"; fi
}

dry_run_print() {
    printf '%s\n' "location=$location" "tls=$tls" "domain=$domain" "port=$port" "http_publish=$http_publish" \
        "port_suffix=$port_suffix" "updates=$updates" "auto_updates=$auto_updates" "auto_restart=$auto_restart" "firewall=$firewall" \
        "ssh=$ssh" "docker=$docker_kind" "backup=$backup" "proxy=$(pi_proxy_maske "$proxy")" "lang=$PI_LANG"
}

# ---------------------------------------------------------------- 1. System
# Internal network with other containers: upgrading the Docker packages would restart dockerd. So hold these packages
# for apt (only those not held already) and let needrestart only list services.
docker_packages_hold() {
    if [ "$location" != intranet ] || [ "$docker_kind" != present ] || [ -z "$(docker ps -q 2>/dev/null || true)" ]; then return 0; fi
    export NEEDRESTART_MODE=l
    local p held_already
    held_already="$(apt-mark showhold 2>/dev/null || true)"
    for p in docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin docker.io containerd; do
        # shellcheck disable=SC2016
        [ "$(dpkg-query -W -f='${Status}' "$p" 2>/dev/null || true)" = "install ok installed" ] || continue
        ! grep -qxF "$p" <<< "$held_already" || continue
        held+=("$p")
    done
    [ "${#held[@]}" -gt 0 ] || return 0
    apt-mark hold "${held[@]}" >/dev/null
    info docker_packages_held "${held[*]}"
}
# Release held packages again (also from the EXIT trap, e.g. after a failed upgrade)
docker_packages_release() {
    [ "${#held[@]}" -eq 0 ] || apt-mark unhold "${held[@]}" >/dev/null 2>&1 || true
    held=()
}

ca_packages_install() { apt-get update -q && apt-get -y -q install ca-certificates curl; }

# Configure the proxy for apt, the Docker daemon and the system store (CA) before anything is downloaded.
proxy_apply() {
    [ -n "$proxy$proxy_ca" ] || return 0
    if [ -n "$proxy" ]; then
        pi_proxy_files "$proxy" "${apt_direct[@]}"
        ok proxy_registered
    fi
    if [ -n "$proxy_ca" ]; then
        # update-ca-certificates and the certificate store come with the package ca-certificates
        if [ ! -f "$R/etc/ssl/certs/ca-certificates.crt" ] || ! command -v curl >/dev/null; then
            pi_run "$(t r_apt_install "ca-certificates curl")" ca_packages_install
        fi
        pi_ca_insert "$proxy_ca"
    fi
    [ "$docker_kind" = present ] || return 0
    [ -z "$proxy" ] || systemctl daemon-reload
    if [ "$docker_restart" = yes ]; then
        pi_run "$(t r_docker_restart)" systemctl restart docker
        ok docker_new_started
    fi
}

# First line of the 20auto-upgrades written by Pakt: only a file with this line is removed on "no".
# (The text stays German: it identifies files written by earlier versions.)
UU_KENNUNG='// Pakt: automatic security updates, created by deploy/server-setup.sh'

system_setup() {
    pi_step s_system
    proxy_apply
    pi_run "$(t r_apt_update)" apt-get update -q
    docker_packages_hold
    if [ "$updates" = yes ]; then
        pi_run "$(t r_apt_upgrade)" apt-get -y -q -o Dpkg::Options::=--force-confold upgrade
    else
        info upgrade_off
    fi
    local packages=(ca-certificates curl gnupg openssl)
    if [ "$auto_updates" = yes ]; then packages+=(unattended-upgrades apt-listchanges); fi
    if [ "$location" = internet ]; then packages+=(ufw fail2ban); fi
    pi_run "$(t r_apt_install "${packages[*]}")" apt-get -y -q install "${packages[@]}"
    docker_packages_release

    pi_step s_updates
    local conf="$R/etc/apt/apt.conf.d" restart=false
    if [ "$auto_updates" = yes ]; then
        [ "$auto_restart" != yes ] || restart=true
        install -d "$conf"
        {
            printf '%s\n' "$UU_KENNUNG"
            printf '%s\n' 'APT::Periodic::Update-Package-Lists "1";' 'APT::Periodic::Unattended-Upgrade "1";' 'APT::Periodic::AutocleanInterval "7";'
        } > "$conf/20auto-upgrades"
        {
            printf '%s\n' '// Pakt: daily security updates; reboot when required (kernel) at 04:30 only if enabled below.'
            printf 'Unattended-Upgrade::Automatic-Reboot "%s";\n' "$restart"
            printf '%s\n' 'Unattended-Upgrade::Automatic-Reboot-Time "04:30";'
            # Remove unused packages automatically only on the publicly reachable server (as before), never internally
            if [ "$location" = internet ]; then printf '%s\n' 'Unattended-Upgrade::Remove-Unused-Dependencies "true";'; fi
        } > "$conf/52pakt-unattended"
        if [ "$restart" = true ]; then ok uu_with_restart; else ok uu_without_restart; fi
    else
        # Earlier settings by Pakt must not remain; a foreign 20auto-upgrades (e.g. from Ubuntu) stays.
        rm -f "$conf/52pakt-unattended"
        if [ -f "$conf/20auto-upgrades" ] && grep -qxF "$UU_KENNUNG" "$conf/20auto-upgrades"; then rm -f "$conf/20auto-upgrades"; fi
        info uu_off
    fi
    if [ "$location" = internet ]; then
        timedatectl set-timezone Europe/Berlin 2>/dev/null || ln -sf /usr/share/zoneinfo/Europe/Berlin "$R/etc/localtime"
    fi
    # Small servers: swap, so that the build and PostgreSQL do not run out of memory.
    if [ "$(awk '/MemTotal/ {print int($2/1024)}' /proc/meminfo)" -lt 4000 ] && [ -z "$(swapon --show 2>/dev/null)" ] && [ ! -f "$R/swapfile" ]; then
        if fallocate -l 2G "$R/swapfile" 2>/dev/null && chmod 600 "$R/swapfile" && mkswap "$R/swapfile" >/dev/null && swapon "$R/swapfile" 2>/dev/null; then
            echo "/swapfile none swap sw 0 0" >> "$R/etc/fstab"
            ok swap_created
        else
            rm -f "$R/swapfile"
        fi
    fi
}

# ---------------------------------------------------------------- 2. SSH and firewall
ssh_harden() {
    install -d -m 700 "$R/root/.ssh"
    touch "$R/root/.ssh/authorized_keys" && chmod 600 "$R/root/.ssh/authorized_keys"
    grep -qxF "$ssh_key" "$R/root/.ssh/authorized_keys" || echo "$ssh_key" >> "$R/root/.ssh/authorized_keys"
    install -d "$R/etc/ssh/sshd_config.d"
    cat > "$R/etc/ssh/sshd_config.d/10-pakt.conf" <<'EOF'
# Pakt: key-based login only.
PasswordAuthentication no
KbdInteractiveAuthentication no
PermitRootLogin prohibit-password
X11Forwarding no
MaxAuthTries 3
EOF
    if sshd -t 2>/dev/null; then
        systemctl reload ssh 2>/dev/null || systemctl reload sshd 2>/dev/null || true
        ok ssh_only_key
    else
        rm -f "$R/etc/ssh/sshd_config.d/10-pakt.conf"
        warn ssh_conf_invalid >&2
    fi
}

ssh_and_firewall() {
    pi_step s_ssh_firewall
    if [ "$location" = internet ]; then
        if [ -n "$ssh_key" ]; then ssh_harden; else warn ssh_without_key; fi
        systemctl enable --now fail2ban >/dev/null 2>&1 || true
    else
        info ssh_unchanged
    fi
    case "$firewall" in
        harden)
            # Only add rules, never "ufw --force reset": existing rules stay, and SSH stays reachable on the
            # port(s) sshd actually uses (a custom port would otherwise lock the administrator out).
            ufw default deny incoming >/dev/null
            ufw default allow outgoing >/dev/null
            local sp
            for sp in $(ssh_ports); do ufw limit "$sp/tcp" >/dev/null; done
            ufw allow 80/tcp >/dev/null
            ufw allow 443/tcp >/dev/null
            ufw --force enable >/dev/null
            ok firewall_hardened "$(ssh_ports_text)"
            ;;
        add)
            ufw allow "$port/tcp" >/dev/null
            ok firewall_added "$port"
            if [ "$http_publish" = 80 ]; then
                ufw allow 80/tcp >/dev/null
                ok firewall_added 80
            fi
            ;;
        *) info firewall_unchanged "$port" ;;
    esac
}

# ---------------------------------------------------------------- 3. Docker
# Signing key of Docker's repository. The proxy is a bash prefix assignment (curl's environment), never an argument of
# env: credentials stay out of the process list.
docker_key_fetch() {
    if [ -n "$proxy" ]; then
        https_proxy="$proxy" curl -fsSL "https://download.docker.com/linux/$ID/gpg" -o "$R/etc/apt/keyrings/docker.asc"
    else
        curl -fsSL "https://download.docker.com/linux/$ID/gpg" -o "$R/etc/apt/keyrings/docker.asc"
    fi
}
docker_packages_install() {
    apt-get update -q && apt-get -y -q install docker-ce docker-ce-cli containerd.io docker-buildx-plugin docker-compose-plugin
}

docker_setup() {
    pi_step s_docker
    if [ "$docker_kind" = installieren ]; then
        install -m 0755 -d "$R/etc/apt/keyrings" "$R/etc/apt/sources.list.d"
        pi_run "$(t r_docker_key)" docker_key_fetch
        chmod a+r "$R/etc/apt/keyrings/docker.asc"
        echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/docker.asc] https://download.docker.com/linux/$ID ${VERSION_CODENAME} stable" \
            > "$R/etc/apt/sources.list.d/docker.list"
        pi_run "$(t r_docker_install)" docker_packages_install
    else
        ok docker_present
    fi
    install -d "$R/etc/docker"
    if [ ! -f "$R/etc/docker/daemon.json" ]; then
        if [ -z "$(docker ps -q 2>/dev/null || true)" ]; then
            # Limit the logs, otherwise the disk fills up over the months.
            echo '{ "log-driver": "json-file", "log-opts": { "max-size": "20m", "max-file": "5" }, "live-restore": true }' > "$R/etc/docker/daemon.json"
            systemctl restart docker 2>/dev/null || true
        else
            # Other containers are running: neither reconfigure nor restart Docker.
            warn docker_logs
        fi
    fi
    systemctl enable --now docker >/dev/null 2>&1 || true
    docker info >/dev/null || fail docker_running_not
    if [ -n "$registry_user" ]; then
        # Stays in /root/.docker/config.json for deploy/update.sh; hence a token that can only read.
        printf '%s\n' "$registry_token" | docker login "${image%%/*}" -u "$registry_user" --password-stdin >/dev/null \
            || fail registry_error "${image%%/*}"
        registry_token=""
        ok registry_logged_in "${image%%/*}"
    fi
}

# ---------------------------------------------------------------- 4. Pakt
secret() { openssl rand -base64 48 | tr -dc 'A-Za-z0-9' | head -c 40; }

# Certificate and key to deploy/tls/ (Caddy reads them there under /tls)
tls_files_copy() {
    local pair source_file target
    for pair in "$certificate:tls/pakt.crt" "$key:tls/pakt.key"; do
        source_file="${pair%:*}" target="${pair##*:}"
        [ "$source_file" = "$(realpath -m -- "$target")" ] || install -m 600 "$source_file" "$target"
        chmod 600 "$target"
    done
    ok tls_copied
}

env_write() {
    pi_step s_pakt "$domain"
    cd "$source/deploy"
    install -d tls
    if [ ! -f .env ]; then
        install -m 600 .env.example .env
        for name in POSTGRES_PASSWORD PAKT_OWNER_PASSWORD PAKT_APP_PASSWORD PAKT_HEALTH_TOKEN; do pi_env_set .env "$name" "$(secret)"; done
        ok env_created
    else
        # On repetition the passwords stay; new secrets only where they are still missing.
        [ -n "$(pi_env_value .env PAKT_HEALTH_TOKEN)" ] || pi_env_set .env PAKT_HEALTH_TOKEN "$(secret)"
        ok env_present
    fi
    pi_env_set .env PAKT_ORT "$location"
    pi_env_set .env PAKT_DOMAIN "$domain"
    # With backup=generate, pakt_start writes the key as soon as it has been created and confirmed.
    [ "$backup" = generate ] || pi_env_set .env BACKUP_AGE_RECIPIENT "$backup_key"
    pi_env_set .env PAKT_SECURITY_CONTACT "mailto:security@$domain"
    pi_env_set .env PAKT_HTTPS_PORT "$port"
    pi_env_set .env PAKT_HTTP_PUBLISH "$http_publish"
    pi_env_set .env PAKT_PORT_SUFFIX "$port_suffix"
    [ -z "$proxy$proxy_ca" ] || pi_proxy_env .env "$proxy" "$proxy_ca" "$domain"
    case "$tls" in
        internal) pi_env_set .env PAKT_TLS "tls internal" ;;
        custom) tls_files_copy; pi_env_set .env PAKT_TLS "tls /tls/pakt.crt /tls/pakt.key" ;;
        *) sed -i 's/^PAKT_TLS=.*/# PAKT_TLS=/' .env ;;
    esac
    if [ -n "$image" ]; then pi_env_set .env PAKT_IMAGE "$image"; pi_env_set .env PAKT_VERSION "$version"; fi
    if [ -n "$archive" ]; then pi_env_set .env PAKT_IMAGE ""; pi_env_set .env PAKT_VERSION "$version"; fi
    if [ -n "$rclone" ]; then
        install -m 600 "$rclone" backup.rclone.conf
        pi_env_set .env BACKUP_RCLONE_REMOTE "$rclone_target"
        grep -q '^RCLONE_CONFIG=' backup.env 2>/dev/null || echo "RCLONE_CONFIG=/backup.rclone.conf" >> backup.env
        chmod 600 backup.env
    fi
}

# Compose checks whether BACKUP_AGE_RECIPIENT is set when reading compose.yaml, even for pull and build.
# As long as the key is not yet in .env (backup=generate), only this one call gets a placeholder as a prefix
# assignment (never exported, never in .env); "docker compose up" reads the real value from .env.
compose_upfront() {
    if [ -z "$(pi_env_value .env BACKUP_AGE_RECIPIENT)" ]; then
        BACKUP_AGE_RECIPIENT="age1platzhalter-nur-fuer-compose-vor-dem-key" docker compose "$@"
    else
        docker compose "$@"
    fi
}

# cosign_check REF DOCKER_ARGS…: signature of an image; the proxy as a bash prefix assignment (environment)
cosign_check() {
    local ref="$1"
    shift
    local command=("${PI_DOCKER:-docker}" run --rm "$@" -v "$PWD/cosign.pub:/cosign.pub:ro" gcr.io/projectsigstore/cosign:v2.4.1@sha256:b03690aa52bfe94054187142fba24dc54137650682810633901767d8a3e15b31 \
        verify --key /cosign.pub --insecure-ignore-tlog=true "$ref")
    if [ -n "$proxy" ]; then
        HTTPS_PROXY="$proxy" HTTP_PROXY="$proxy" NO_PROXY=localhost,127.0.0.1 "${command[@]}" >/dev/null
    else
        "${command[@]}" >/dev/null
    fi
}

images_provide() {
    if [ -n "$archive" ]; then
        if [ -f cosign.pub ]; then
            [ -f "$archive.sig" ] || fail signature_missing "$archive.sig"
            local tmp
            tmp="$(mktemp)"
            base64 -d < "$archive.sig" > "$tmp" || fail signature_unreadable "$archive.sig"
            openssl dgst -sha256 -verify cosign.pub -signature "$tmp" "$archive" >/dev/null 2>&1 || { rm -f "$tmp"; fail signature_invalid "$archive"; }
            rm -f "$tmp"
            ok signature_valid "$(basename "$archive")"
        else
            warn cosign_missing
        fi
        pi_run "$(t r_images_load)" docker load -q -i "$archive"
        pi_run "$(t r_images_pull)" compose_upfront pull -q db caddy
    elif [ -n "$image" ]; then
        pi_run "$(t r_images_pull)" compose_upfront pull -q
        if [ -f cosign.pub ]; then
            # Like deploy/update.sh: only start signed images. cosign also needs the registry login.
            local auth=()
            [ -f "$R/root/.docker/config.json" ] && auth=(--user 0 -e DOCKER_CONFIG=/docker -v "$R/root/.docker:/docker:ro")
            # The proxy values go via the environment of docker run (-e NAME without a value), not as an argument (credentials)
            [ -z "$proxy" ] || auth+=(-e HTTPS_PROXY -e HTTP_PROXY -e NO_PROXY)
            # After update-ca-certificates the system list also contains the proxy CA; with SSL_CERT_FILE Go replaces its
            # roots, hence the whole list instead of just the CA (targets not inspected by the proxy need the public roots).
            [ -z "$proxy_ca" ] || auth+=(-v "$R/etc/ssl/certs/ca-certificates.crt:/ca-bundle.crt:ro" -e SSL_CERT_FILE=/ca-bundle.crt)
            for ref in "$image:$version" "$image-backup:$version"; do
                pi_run "$(t r_cosign "$ref")" cosign_check "$ref" "${auth[@]}" || fail signature_ref_invalid "$ref"
                ok signature_valid "$ref"
            done
        else
            warn cosign_missing
        fi
    else
        pi_run "$(t r_images_build)" compose_upfront build -q
    fi
}

# Create the backup key (after the images, before "docker compose up": Compose requires BACKUP_AGE_RECIPIENT)
key_generate() {
    local ver="${version:-$(pi_env_value .env PAKT_VERSION)}"
    pi_age_generate "${image:-pakt}-backup:${ver:-latest}" || fail age_keygen_error
    pi_age_show_and_confirm
    pi_tty_close
    pi_env_set .env BACKUP_AGE_RECIPIENT "$PI_AGE_PUBLIC"
}

pakt_start() {
    pi_step s_start
    images_provide
    [ "$backup" != generate ] || key_generate
    [ "${PAKT_TEST_BIS:-}" != key ] || exit 0
    pi_run "$(t r_compose_up)" docker compose up -d
}

# ---------------------------------------------------------------- 5. Check
pakt_check() {
    pi_step s_warten
    local ready=0
    pi_spin_start "$(t r_warten)"
    for _ in $(seq 1 90); do
        # Built-in check of the service (the image has neither curl nor wget).
        if docker compose exec -T pakt /app/server healthcheck --ready >/dev/null 2>&1; then ready=1; break; fi
        sleep 2
    done
    pi_spin_stop
    [ $ready = 1 ] || { docker compose logs --tail 40 pakt >&2; fail pakt_responds_not; }
    ok pakt_responds "$(docker compose exec -T caddy wget -qO- http://pakt:8080/health 2>/dev/null || echo ok)"
}

# Internal CA: fetch the root certificate from the Caddy volume (created on first start), wait at most 60 s.
# Sets root_cert to the file on success.
root_cert=""
root_cert_fetch() {
    local target="$source/pakt-root-ca.crt" path=/data/caddy/pki/authorities/local/root.crt
    pi_spin_start "$(t r_root_cert)"
    for _ in $(seq 1 30); do
        if docker compose exec -T caddy test -f "$path" >/dev/null 2>&1 && docker compose cp "caddy:$path" "$target" >/dev/null 2>&1; then
            chmod 644 "$target"
            pi_spin_stop
            root_cert="$target"
            return 0
        fi
        sleep 2
    done
    pi_spin_stop
    pi_warn root_cert_missing "$target" >&2
}

# Final summary: box with address, setup code and where things are, then the next steps
finish() {
    local code address="https://$domain$port_suffix" fields=() n=1
    code="$(docker compose exec -T pakt cat /data/setup-code.txt 2>/dev/null | tr -d '\r' | sed -n 's/^Setup code: *//p' | head -n 1 || true)"
    [ "$tls" != internal ] || root_cert_fetch
    pi_done_line s_done
    fields+=("$(t fl_address)" "$address")
    [ -z "$code" ] || fields+=("$(t fl_code)" "$(t f_code "$code")")
    [ -z "$root_cert" ] || fields+=("$(t fl_root_cert)" "$root_cert")
    fields+=("$(t fl_credentials)" "$(t f_credentials "$source/deploy/.env")")
    fields+=("$(t fl_monitoring)" "$address/health" "" "$(t f_monitoring_auth)")
    fields+=("$(t fl_updates)" "$(t f_updates)")
    fields+=("$(t fl_logs)" "$(t f_logs "$source/deploy")")
    [ -z "$PI_LOG_OK" ] || fields+=("$(t fl_installer)" "$PI_LOG")
    pi_box "$(t f_title)" "${fields[@]}"
    printf '\n%s%s%s\n' "$PI_C_BOLD" "$(t f_rest)" "$PI_C_RESET"
    if [ -n "$root_cert" ]; then
        pi_number "$n" "$(t f_rest_ca "$domain" "$root_cert") $(t f_rest_ca_passkeys)"
        n=$((n + 1))
    fi
    pi_number "$n" "$(t f_rest_open "$address")"
    pi_number $((n + 1)) "$(t f_rest_doku)"
}

# Clean up the loader's download folder (PAKT_DOWNLOAD_DIR/<version>/) after a successful setup:
# only the known files, only if the archive lies directly in a version folder below it, never recursively.
download_clean_up() {
    local base="${PAKT_DOWNLOAD_DIR:-}" folder f
    [ -n "$base" ] && [ -n "$archive" ] || return 0
    base="$(realpath -m -- "$base")"
    folder="$(dirname "$archive")"
    [ "$(dirname "$folder")" = "$base" ] && [ "$base" != / ] || return 0
    for f in "$folder"/pakt-deploy-*.zip "$folder"/pakt-*-*.tar; do
        [ -f "$f" ] || continue
        rm -f -- "$f" "$f.sig"
    done
    rmdir -- "$folder" 2>/dev/null || true
    rmdir -- "$base" 2>/dev/null || true
}

# ---------------------------------------------------------------- Main
switch_check
interactive=""
if pi_interactive; then interactive=1; fi
defaults_lesen
proxy="${proxy:-$env_proxy}"
[ -n "$proxy_ca" ] || proxy_ca="$env_ca"
header_print
docker_determine
location_determine
domain_determine
tls_determine
port_determine
network_determine
backup_determine
maintenance_determine
firewall_determine
summary

if [ -n "$dry_run" ]; then dry_run_print; exit 0; fi
if [ -n "$interactive" ] && [ -z "$assume_yes" ]; then
    start=""
    echo >&2
    pi_yes_no start "$(t ask_start)" j
    [ "$start" = yes ] || { pi_message abort; exit 0; }
fi
# The terminal stays open if the backup key has to be confirmed shortly.
[ -z "$PI_TTY_OFFEN" ] || [ "$backup" = generate ] || pi_tty_close

system_setup
ssh_and_firewall
docker_setup
env_write
[ "${PAKT_TEST_BIS:-}" != env ] || exit 0
pakt_start
pakt_check
finish
download_clean_up
