#!/usr/bin/env bash
# All checks with one command, on Linux and Windows (Git Bash or WSL).
#   tools/check.sh unit    unit tests (cargo test --workspace, in the build container) and test of tools/lib.sh
#   tools/check.sh api     API test against a fresh test instance (tools/test-stack.sh, needs Python 3)
#   tools/check.sh ui      click-through test with Playwright against a fresh test instance (in a container)
#   tools/check.sh a11y    accessibility (WCAG 2.2 A/AA, axe-core) against a fresh test instance
#   tools/check.sh layout  overlaps and cut-off texts at several window widths against a fresh test instance
#   tools/check.sh i18n    texts without an English entry in crates/ui/i18n/en.tsv (needs Python 3)
#   tools/check.sh all     everything in sequence, then the test instance is removed
# Prerequisite for api, ui, a11y and layout: run ./build.sh once (server and UI built).
# Screenshots and reports from ui, a11y and layout end up in data/.
. "$(dirname "$0")/lib.sh"
PLAYWRIGHT_IMAGE="mcr.microsoft.com/playwright:v1.49.1-noble"

python_cmd() {
    local candidate
    for candidate in python3 python py; do
        if command -v "$candidate" >/dev/null 2>&1 && "$candidate" -c 'import sys; sys.exit(sys.version_info < (3, 9))' 2>/dev/null; then
            echo "$candidate"; return 0
        fi
    done
    fail "Python 3 not found (Linux: python3, Windows: py)."
}

unit() {
    bash "$ROOT/tools/lib-test.sh"
    "$ENGINE" run --rm -v "$DROOT:/src" -v pakt-target:/src/target -v pakt-cargo:/usr/local/cargo/registry \
        -w /src "$BUILDER_IMAGE" cargo test --workspace
}
api() {
    bash "$ROOT/tools/test-stack.sh"
    "$(python_cmd)" -I "$ROOT/tools/api-test.py"
}
playwright() {
    bash "$ROOT/tools/test-stack.sh"
    mkdir -p "$ROOT/data"
    # In the Pakt container's network: localhost is a secure context (required for passkeys).
    "$ENGINE" run --rm --network container:bt-test -v bt-test-data:/data:ro -v bt-test-setup-data:/setup:ro -e "PAKT_VERSION=$(pakt_version)" \
        -v "$DROOT/tools:/t" -v "$DROOT/data:/out" -w /t "$PLAYWRIGHT_IMAGE" sh -c "npm i --silent --no-save $1 && node $2" \
        || status=$?
    give_back "$PLAYWRIGHT_IMAGE" data tools/node_modules tools/package.json tools/package-lock.json
    return "${status:-0}"
}
i18n() { "$(python_cmd)" -I "$ROOT/tools/i18n-check.py"; }

case "${1:-}" in
    unit) unit ;;
    api) api ;;
    ui) playwright "playwright@1.49.1" ui-test.mjs ;;
    a11y) playwright "playwright@1.49.1 axe-core@4.10.2" a11y-check.mjs ;;
    layout) playwright "playwright@1.49.1" layout-check.mjs ;;
    i18n) i18n ;;
    all)
        unit
        i18n
        api
        playwright "playwright@1.49.1" ui-test.mjs
        playwright "playwright@1.49.1 axe-core@4.10.2" a11y-check.mjs
        playwright "playwright@1.49.1" layout-check.mjs
        bash "$ROOT/tools/test-stack.sh" --remove
        ;;
    *) sed -n '2,11p' "$0" | sed 's/^# \{0,1\}//'; exit 2 ;;
esac
