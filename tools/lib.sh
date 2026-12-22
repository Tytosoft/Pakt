# Shared settings for the scripts under tools/ and build.sh (sourced with ".").
# Runs on Linux, macOS and Windows (Git Bash or WSL); only bash and Docker or Podman are required.
set -euo pipefail
# Git Bash on Windows would rewrite paths like /src into Windows paths.
export MSYS_NO_PATHCONV=1

# ROOT: project folder for the shell. DROOT: the same folder for "-v" of a container (C:/… under Git Bash).
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
docker_path() { (cd "$1" && (pwd -W 2>/dev/null || pwd)); }
DROOT="$(docker_path "$ROOT")"
LOCAL="$ROOT/.local"
DLOCAL="$DROOT/.local"

# Read the workspace version from Cargo.toml.
pakt_version() { sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1 | tr -d '\r'; }

BUILDER_IMAGE="pakt-ui-builder"
BACKUP_IMAGE="pakt-backup"

fail() { echo "Error: $*" >&2; exit 1; }
warn() { echo "Warning: $*" >&2; }
# Container engine for the development scripts: Docker if this user may use it, otherwise Podman (without root).
# Fixed choice: PAKT_ENGINE=docker|podman, or the word in .local/engine. Running Pakt in production (deploy/) uses Docker.
choose_engine() {
    local wanted="${PAKT_ENGINE:-}"
    [ -n "$wanted" ] || [ ! -f "$LOCAL/engine" ] || wanted="$(tr -d '[:space:]' < "$LOCAL/engine")"
    case "$wanted" in
        docker|podman) echo "$wanted" ;;
        "") if docker ps >/dev/null 2>&1 || ! command -v podman >/dev/null 2>&1; then echo docker; else echo podman; fi ;;
        *) fail "Unknown container engine '$wanted' (docker or podman)." ;;
    esac
}
ENGINE="$(choose_engine)"
export PAKT_ENGINE="$ENGINE"
# Is a container with exactly this name running?
running() { [ -n "$("$ENGINE" ps -q --filter "name=^$1\$")" ]; }
# Random password of letters and digits (32 bytes, Base64 without special characters).
new_secret() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9'; }
# Containers run as root. With Docker on Linux, files they write into the project folder are then owned by root;
# give_back <image> <path relative to the project>… returns them to the calling user. Docker Desktop (Windows, macOS)
# and Podman without root assign files to the user anyway; there the function does nothing.
give_back() {
    local image="$1" path targets=()
    shift
    [ "$(uname -s)" = "Linux" ] && [ "$(id -u)" != 0 ] || return 0
    for path in "$@"; do
        [ -e "$ROOT/$path" ] && [ -n "$(find "$ROOT/$path" ! -user "$(id -u)" -print -quit 2>/dev/null)" ] && targets+=("/src/$path")
    done
    [ ${#targets[@]} -gt 0 ] || return 0
    "$ENGINE" run --rm -v "$DROOT:/src" --entrypoint chown "$image" -R "$(id -u):$(id -g)" "${targets[@]}" >/dev/null 2>&1 \
        || warn "Could not reset the owner of ${*} (sudo chown -R \$USER ${*})."
}
# Waits until a text appears in a container's log (at most $3 seconds).
wait_log() {
    local i
    for ((i = 0; i < $3; i++)); do
        "$ENGINE" logs "$1" 2>&1 | grep -q "$2" && return 0
        sleep 1
    done
    return 1
}
