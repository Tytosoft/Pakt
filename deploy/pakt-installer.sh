#!/usr/bin/env bash
# shellcheck disable=SC2034,SC2119,SC2120
# Pakt installer (loader): downloads the latest release, verifies its signatures and starts the setup
# (deploy/server-setup.sh from the release). Download it first, then run it as root. Do not pipe it into a shell:
# programs that read stdin along the way would swallow the rest of the script.
#   curl -fLO https://github.com/Tytosoft/Pakt/releases/latest/download/pakt-installer.sh
#   sudo bash pakt-installer.sh [--proxy URL] [--proxy-ca FILE] [--lang en|de] [setup options]
#
# Options of the installer:
#   --proxy URL       outbound HTTP(S) proxy (http://[user:password@]host:port); passed on via the environment only
#   --proxy-ca FILE   CA certificate (PEM) of a TLS-inspecting proxy
#   --lang en|de      language (default: English; German with --lang de or the environment variable PAKT_LANG=de)
#   -h, --help        this help
# All other options go to the setup (deploy/server-setup.sh), for example:
#   --location intranet|internet  --domain NAME  --tls internal|custom|letsencrypt  --port N  --backup-key age1…
#   --yes   no confirmation before the installation starts (unattended)
# Full list: docs/operations.md (German: docs/de/operations.md).
#
# Output: on a terminal with colours, a progress bar and a spinner (command output goes to
# /var/log/pakt-installer.log); plain one-line messages in logs and pipes, with NO_COLOR, TERM=dumb or --yes.
#
# This file is a template: tools/release.py installer inserts the download address and the signing key and embeds
# deploy/installer-lib.sh.
# Test only: PAKT_ZIEL (instead of /opt/pakt, allows a run without root), PAKT_DOWNLOAD_DIR (instead of
# /opt/pakt-download), PAKT_OS_RELEASE, PI_ARCH (instead of dpkg), PAKT_EINRICHTEN (command instead of
# server-setup.sh), PI_DOCKER, PI_CURL, PI_APT_GET, PI_UNZIP, PAKT_TTY.
set -euo pipefail

# @@LIB@@

BASE='@@BASE_URL@@'
FEED_PATH='@@FEED_PATH@@'
DL_PATH='@@DL_PATH@@'

pub_write() {
    cat > "$1" <<'PAKT_PUB'
@@COSIGN_PUB@@
PAKT_PUB
}

# All output of the loader goes to stderr; stdout belongs to the setup that follows.
fail() { pi_error_line "$(t error "$(t "$@")")"; exit 1; }
ok() { pi_ok "$@" >&2; }
info() { pi_info "$@" >&2; }

# ---------------------------------------------------------------- Options
proxy="" proxy_ca="" rest=() unattended=""
vorher=""
for a in "$@"; do
    [ "$vorher" != --lang ] || pi_language "$a"
    case "$a" in
        -h | --help) sed -n '3,/^set -euo/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'; exit 0 ;;
        --yes) unattended=1 ;;
    esac
    vorher="$a"
done
while [ $# -gt 0 ]; do
    case "$1" in
        --proxy | --proxy-ca | --lang)
            [ $# -ge 2 ] || { pi_message loader_option_missing "$1"; exit 2; }
            case "$1" in
                --proxy) proxy="$2"; pi_proxy_ok "$proxy" 2>/dev/null || { printf '%s\n' "$(t error "$(t option_value "$1" "$(pi_proxy_maske "$2")")")" >&2; exit 2; } ;;
                --proxy-ca) proxy_ca="$2" ;;
                --lang) case "$2" in de | en) ;; *) printf '%s\n' "$(t error "$(t option_value "$1" "$2")")" >&2; exit 2 ;; esac ;;
            esac
            shift 2
            ;;
        *) rest+=("$1"); shift ;;
    esac
done

target="${PAKT_ZIEL:-/opt/pakt}"
dl_base="${PAKT_DOWNLOAD_DIR:-/opt/pakt-download}"
curl_bin="${PI_CURL:-curl}"
unzip_bin="${PI_UNZIP:-unzip}"
docker_bin="${PI_DOCKER:-docker}"
# Installer log for command output in fancy mode (test run: next to the target folder)
if [ -n "${PAKT_ZIEL:-}" ]; then PI_LOG="$target.log"; else PI_LOG=/var/log/pakt-installer.log; fi

# Output mode and the step counter for the whole run (loader steps, then the steps of the setup)
pi_ui_init ${unattended:+plain}
pi_steps 0 $((PI_LOADER_STEPS + PI_SETUP_STEPS))
tmp=""
loader_end() {
    [ -z "$tmp" ] || rm -rf "$tmp"
    pi_ui_end
}
trap loader_end EXIT
trap 'printf "\n" >&2; exit 130' INT TERM

title="$(t header_title '')"
pi_header "${title% }" "$(t header_tagline)"

# ---------------------------------------------------------------- 1. System
pi_step l_system
[ -n "${PAKT_ZIEL:-}" ] || [ "$(id -u)" = 0 ] || fail root_needed
# shellcheck source=/dev/null
os_info="$( ( . "${PAKT_OS_RELEASE:-/etc/os-release}" 2>/dev/null; printf '%s|%s' "${ID:-}" "${PRETTY_NAME:-?}" ) )"
case "${os_info%%|*}" in debian | ubuntu) ;; *) fail os_not_supported "${os_info#*|}" ;; esac
arch="${PI_ARCH:-$(dpkg --print-architecture 2>/dev/null || true)}"
case "$arch" in amd64 | arm64) ;; *) fail loader_arch "${arch:-?}" ;; esac
command -v "$curl_bin" >/dev/null 2>&1 || fail loader_tool_missing curl curl
command -v openssl >/dev/null 2>&1 || fail loader_tool_missing openssl openssl

# Existing installation: if Pakt is running, the loader is the wrong tool
if [ -f "$target/deploy/.env" ] && command -v "$docker_bin" >/dev/null 2>&1; then
    running="$("$docker_bin" ps -q --filter label=com.docker.compose.project=pakt 2>/dev/null || true)"
    [ -z "$running" ] || fail already_installiert "$target" "$target"
fi
ok loader_system "${os_info#*|}" "$arch"

# ---------------------------------------------------------------- 2. Connectivity check, before anything is downloaded or installed
# The download address, the apt sources, Docker Hub and (if Docker is missing) download.docker.com, as in
# server-setup.sh. The download address and the apt sources with their scheme and port, everything else via HTTPS.
pi_step l_network
base_schema="${BASE%%://*}"
host="${BASE#*://}"
host="${host%%/*}"

ca_empty_ok() {
    [ -z "$1" ] && return 0
    { [ -r "$1" ] && openssl x509 -in "$1" -noout 2>/dev/null; } && return 0
    pi_message ca_invalid "$1"
    return 1
}
proxy_empty_ok() { [ -z "$1" ] || pi_proxy_ok "$1"; }

# connection_missing TARGET…: fills missing (unreachable addresses) and only_tls (1 if all failures are certificate
# errors); PI_NETWORK_DIRECT names apt sources that are reachable directly despite a proxy (same check as server-setup.sh)
missing=() only_tls=1 PI_NETWORK_DIRECT=() shown=""
connection_missing() {
    pi_network_check "$proxy" "$proxy_ca" "$@"
    missing=("${PI_NETWORK_MISSING[@]}") only_tls="$PI_NETWORK_ONLY_TLS" shown=""
}
# Result of the last check: how many failed, and the list of all addresses
missing_report() {
    [ -z "$shown" ] || return 0
    pi_warn network_not_all "${#missing[@]}" $((${#missing[@]} + ${#PI_NETWORK_OK[@]})) >&2
    pi_network_list
    shown=1
}

# connection_check HOST…: with a terminal, ask for a proxy or a CA; otherwise abort with the list
connection_check() {
    local default="${https_proxy:-${HTTPS_PROXY:-}}"
    connection_missing "$@"
    if [ "${#missing[@]}" -gt 0 ] && [ "$only_tls" = 0 ] && [ -z "$proxy" ] && pi_interactive; then
        missing_report
        echo >&2
        pi_ask proxy "$(t ask_proxy)" "$default" proxy_empty_ok "$(pi_proxy_maske "$default")"
        [ -z "$proxy" ] || connection_missing "$@"
    fi
    if [ "${#missing[@]}" -gt 0 ] && [ "$only_tls" = 1 ] && [ -z "$proxy_ca" ] && pi_interactive; then
        missing_report
        echo >&2
        pi_ask proxy_ca "$(t ask_ca)" "" ca_empty_ok
        if [ -n "$proxy_ca" ]; then proxy_ca="$(realpath -m -- "$proxy_ca")"; connection_missing "$@"; fi
    fi
    if [ "${#missing[@]}" -gt 0 ]; then
        missing_report
        pi_message targets_release
        exit 1
    fi
    ok network_all_ok "${#PI_NETWORK_OK[@]}"
}
if [ -n "$proxy_ca" ]; then
    ca_empty_ok "$proxy_ca" 2>/dev/null || { pi_message ca_invalid "$proxy_ca"; exit 2; }
    proxy_ca="$(realpath -m -- "$proxy_ca")"
fi
mapfile -t targets < <(pi_targets_determine "$(command -v "$docker_bin" >/dev/null 2>&1 || echo 1)")
# GitHub redirects release files to a separate file server
extra=()
[ "$host" != github.com ] || extra=("https://release-assets.githubusercontent.com")
connection_check "$base_schema://$host" "${extra[@]}" "${targets[@]}"
pi_tty_close

# ---------------------------------------------------------------- 3. Download
# holen URL FILE [progress]: curl with the proxy from the environment (credentials never in the argument list); for an
# https address curl follows redirects to https only. "progress": curl's progress bar (fancy mode on a real terminal).
holen() {
    local args=(-fSL --retry 3 -o "$2") rc=0 bar=""
    if [ "${3:-}" = progress ] && [ -n "$PI_FANCY" ] && [ -t 2 ]; then bar=1; args+=(--progress-bar); else args+=(-sS); fi
    [ "$base_schema" != https ] || args+=(--proto-redir '=https')
    [ -z "$proxy_ca" ] || args+=(--cacert "$proxy_ca")
    if [ -n "$proxy" ]; then
        http_proxy="$proxy" https_proxy="$proxy" "$curl_bin" "${args[@]}" "$1" || rc=$?
    else
        "$curl_bin" "${args[@]}" --noproxy '*' "$1" || rc=$?
    fi
    # Remove curl's finished progress line; the status line replaces it
    if [ -n "$bar" ] && [ "$rc" = 0 ]; then printf '\e[1A\r\e[K' >&2; fi
    return "$rc"
}
size() { awk '{ if ($1 >= 1048576) printf "%.1f MB", $1 / 1048576; else printf "%.0f KB", $1 / 1024 }' <<< "$(stat -c %s "$1")"; }

pi_step l_load
tmp="$(mktemp -d)"
pub_write "$tmp/pub.pem"

feed_url="$BASE$FEED_PATH"
holen "$feed_url" "$tmp/update.json" || fail loader_feed "$feed_url"
version="$(tr -d '\r\n' < "$tmp/update.json" | grep -o '"latest"[[:space:]]*:[[:space:]]*"[^"]*"' | head -n 1 | sed 's/.*:[[:space:]]*"\([^"]*\)"$/\1/' || true)"
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || fail loader_feed "$feed_url"

dl="$dl_base/$version"
zip_name="pakt-deploy-$version.zip"
tar_name="pakt-$version-$arch.tar"
info loader_load "$version" "$arch" "$dl"
# Download folder: root only (in tests: the calling user), not writable by others, not a symlink
dl_owner="$(id -u)"
[ -n "${PAKT_ZIEL:-}" ] || dl_owner=0
folder_sicher() {
    [ ! -e "$1" ] && [ ! -L "$1" ] && return 0
    [ -d "$1" ] && [ ! -L "$1" ] && [ "$(stat -c %u "$1")" = "$dl_owner" ] && [ $((8#$(stat -c %a "$1") & 8#022)) = 0 ] && return 0
    fail loader_dl_unsicher "$1"
}
folder_sicher "$dl_base"
folder_sicher "$dl"
install -d -m 700 "$dl_base" "$dl"

# signature_check FILE: signature FILE.sig with the built-in key
signature_check() {
    local sig="$tmp/sig.bin"
    base64 -d < "$1.sig" > "$sig" 2>/dev/null || return 2
    openssl dgst -sha256 -verify "$tmp/pub.pem" -signature "$sig" "$1" >/dev/null 2>&1
}

for name in "$zip_name" "$tar_name"; do
    holen "$BASE$DL_PATH$name.sig" "$dl/$name.sig" || fail loader_download "$name.sig" "$dl"
    # Already downloaded completely and valid (repeated run): do not download again
    if [ -f "$dl/$name" ] && signature_check "$dl/$name"; then ok loader_already_present "$name"; continue; fi
    holen "$BASE$DL_PATH$name" "$dl/$name" progress || fail loader_download "$name" "$dl"
    ok loader_loaded "$name ($(size "$dl/$name"))"
done

# ---------------------------------------------------------------- 4. Signatures
pi_step l_signaturen
for name in "$zip_name" "$tar_name"; do
    rc=0
    signature_check "$dl/$name" || rc=$?
    [ "$rc" != 2 ] || fail signature_unreadable "$name.sig"
    [ "$rc" = 0 ] || fail signature_invalid "$name"
    ok signature_valid "$name"
done

# ---------------------------------------------------------------- 5. Unpack
pi_step l_unpack
if ! command -v "$unzip_bin" >/dev/null 2>&1; then
    # Proxy for apt from a file (0600) instead of the argument list
    apt_conf="$tmp/apt.conf"
    : > "$apt_conf"
    chmod 600 "$apt_conf"
    # Directly reachable apt sources (internal mirror) do not go through the proxy
    [ -z "$proxy" ] || pi_apt_proxy_inhalt "$proxy" "${PI_NETWORK_DIRECT[@]}" >> "$apt_conf"
    [ -z "$proxy_ca" ] || printf 'Acquire::https::CAInfo "%s";\n' "$proxy_ca" >> "$apt_conf"
    apt="${PI_APT_GET:-apt-get}"
    unzip_install() {
        DEBIAN_FRONTEND=noninteractive "$apt" -c "$apt_conf" -q update \
            && DEBIAN_FRONTEND=noninteractive "$apt" -c "$apt_conf" -y -q install unzip
    }
    pi_run "$(t r_unzip)" unzip_install >&2 || fail loader_unzip_missing
    rm -f "$apt_conf"
    command -v "$unzip_bin" >/dev/null 2>&1 || fail loader_unzip_missing
fi
mkdir -p "$target"
"$unzip_bin" -o -q "$dl/$zip_name" -d "$target"
ok loader_unpacked "$target"

# ---------------------------------------------------------------- Setup
args=(--archive "$dl/$tar_name" --source "$target")
[ -z "$proxy_ca" ] || args+=(--proxy-ca "$proxy_ca")
args+=(--lang "$PI_LANG" "${rest[@]}")
export PAKT_DOWNLOAD_DIR="$dl_base"
# The setup continues the step counter after the loader's steps
export PAKT_PROGRESS_OFFSET="$PI_LOADER_STEPS"
# The proxy (with credentials) is passed via the environment, not via the argument list (/proc/<pid>/cmdline)
unset PAKT_INSTALLER_PROXY
rm -rf "$tmp"
tmp=""
pi_ui_end
trap - EXIT INT TERM
if [ -n "${PAKT_EINRICHTEN:-}" ]; then
    # shellcheck disable=SC2086
    PAKT_INSTALLER_PROXY="$proxy" exec $PAKT_EINRICHTEN "${args[@]}"
fi
PAKT_INSTALLER_PROXY="$proxy" exec bash "$target/deploy/server-setup.sh" "${args[@]}"
