# Shared settings for the scripts under tools/ and build.sh (sourced with ".").
# Runs on Linux, macOS and Windows (Git Bash or WSL); only bash and docker are required.
set -euo pipefail
# Git Bash on Windows would rewrite paths like /src into Windows paths.
export MSYS_NO_PATHCONV=1

# ROOT: project folder for the shell. DROOT: the same folder for "docker -v" (C:/… under Git Bash).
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
# Is a container with exactly this name running?
running() { [ -n "$(docker ps -q --filter "name=^$1\$")" ]; }
# Random password of letters and digits (32 bytes, Base64 without special characters).
new_secret() { head -c 32 /dev/urandom | base64 | tr -dc 'A-Za-z0-9'; }
# Containers run as root. On Linux, files they write into the project folder are then owned by root;
# give_back <image> <path relative to the project>… returns them to the calling user. Docker Desktop
# (Windows, macOS) assigns files to the user anyway; there the function does nothing.
give_back() {
    local image="$1" path targets=()
    shift
    [ "$(uname -s)" = "Linux" ] && [ "$(id -u)" != 0 ] || return 0
    for path in "$@"; do [ -e "$ROOT/$path" ] && targets+=("/src/$path"); done
    [ ${#targets[@]} -gt 0 ] || return 0
    docker run --rm -v "$DROOT:/src" --entrypoint chown "$image" -R "$(id -u):$(id -g)" "${targets[@]}" >/dev/null 2>&1 \
        || warn "Could not reset the owner of ${*} (sudo chown -R \$USER ${*})."
}
# Waits until a text appears in a container's log (at most $3 seconds).
wait_log() {
    local i
    for ((i = 0; i < $3; i++)); do
        docker logs "$1" 2>&1 | grep -q "$2" && return 0
        sleep 1
    done
    return 1
}
