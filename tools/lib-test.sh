#!/usr/bin/env bash
# Tests for tools/lib.sh: which container engine the scripts use, and give_back. Needs neither Docker nor Podman.
#   bash tools/lib-test.sh
set -u
root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
T="$(mktemp -d)"
trap 'rm -rf "$T"' EXIT
passed=0 failed=0
equal() {
    if [ "$2" = "$3" ]; then passed=$((passed + 1)); else failed=$((failed + 1)); echo "  FAIL $1: expected '$2', got '$3'" >&2; fi
}

# A project of its own, so that .local/engine of this computer does not count.
mkdir -p "$T/project/tools" "$T/bin"
cp "$root/tools/lib.sh" "$T/project/tools/"
for tool in bash dirname cat tr sed head id uname find grep; do ln -s "$(command -v "$tool")" "$T/bin/$tool"; done
# Substitutes: "docker" answers only if DOCKER_UP is set; both write down how they were called.
mock() { printf '#!%s\necho "%s $*" >> "%s/calls"\n%s\n' "$(command -v bash)" "$1" "$T" "$2" > "$T/bin/$1"; chmod +x "$T/bin/$1"; }
docker_there() { mock docker '[ -n "${DOCKER_UP:-}" ]'; }
podman_there() { mock podman 'exit 0'; }
# engine [VARIABLE=value…]: the engine lib.sh chooses, or "error"
engine() { env -i PATH="$T/bin" "$@" bash -c '. "$1/tools/lib.sh"; echo "$ENGINE $PAKT_ENGINE"' _ "$T/project" 2>/dev/null || echo error; }

docker_there; podman_there
equal "Docker answers: Docker" "docker docker" "$(engine DOCKER_UP=1)"
equal "no access to Docker: Podman" "podman podman" "$(engine)"
equal "PAKT_ENGINE decides" "podman podman" "$(engine DOCKER_UP=1 PAKT_ENGINE=podman)"
equal "unknown engine" "error" "$(engine PAKT_ENGINE=lxc)"
mkdir -p "$T/project/.local"; echo podman > "$T/project/.local/engine"
equal ".local/engine decides" "podman podman" "$(engine DOCKER_UP=1)"
equal "PAKT_ENGINE before .local/engine" "docker docker" "$(engine DOCKER_UP=1 PAKT_ENGINE=docker)"
rm "$T/project/.local/engine" "$T/bin/podman"
equal "only Docker, not running: Docker (its error message helps)" "docker docker" "$(engine)"
rm "$T/bin/docker"; podman_there
equal "only Podman" "podman podman" "$(engine)"

# With rootless Podman the files already belong to the calling user; a chown would give them to a foreign id.
mkdir -p "$T/project/out"; : > "$T/project/out/file"; : > "$T/calls"
env -i PATH="$T/bin" PAKT_ENGINE=podman bash -c '. "$1/tools/lib.sh"; give_back image out' _ "$T/project"
equal "give_back: own files stay untouched" "" "$(cat "$T/calls")"
# Files of somebody else: "find" reports one.
rm "$T/bin/find"; mock find 'echo /somewhere/file'; : > "$T/calls"
env -i PATH="$T/bin" PAKT_ENGINE=podman bash -c '. "$1/tools/lib.sh"; give_back image out' _ "$T/project"
equal "give_back: foreign files are returned" "1" "$(grep -c '^podman run .*chown' "$T/calls")"

echo "$passed passed, $failed failed"
[ "$failed" = 0 ]
