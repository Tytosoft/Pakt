#!/bin/sh
# Update Pakt safely:  deploy/update.sh <version>      (e.g. deploy/update.sh 1.0.0)
#                      deploy/update.sh stable         latest stable version from the update feed
#                      deploy/update.sh preview        latest preview (otherwise stable)
#                      deploy/update.sh security     security updates for the current series
#                      deploy/update.sh base          only PostgreSQL and Caddy (security updates
#                                                      within their major version, e.g. 18.6 → 18.7)
#                      deploy/update.sh file <archive> from a file, without a registry (e.g. from the
#                                                      GitHub release: pakt-1.0.0-amd64.tar; put the
#                                                      signature pakt-1.0.0-amd64.tar.sig next to it)
#
# Apply security updates automatically (at night, no error if there is none), e.g. as root cron:
#   0 3 * * * cd /opt/pakt/deploy && ./update.sh security >> /var/log/pakt-update.log 2>&1
# Without PAKT_IMAGE (installed from the release archive) stable/preview/security/<version> only report a
# newer version and exit 3 with the files to download; the update itself is then "file <archive>".
#
#   1. fetch the new image (or load it from the file) and verify its signature (if deploy/cosign.pub exists)
#   2. backup now (encrypted, with restore test)
#   3. check the new version's migrations on a copy of the database (pakt_update_check)
#   4. switch over and wait until the new version answers
#   5. then PostgreSQL and Caddy to the latest state of their major version (can be disabled: UPDATE_BASE=0)
#   6. if it does not answer: back to the previous version. Migrations only extend, so the previous version
#      also runs with the newer schema (docs/operations.md, section "Updating")
#
# Prerequisite: PAKT_VERSION in deploy/.env; to fetch the images (everything except "file" and "base") PAKT_IMAGE.
# Run in Git Bash or WSL on Windows. Optional: COSIGN_NETWORK (Docker network for cosign),
# COSIGN_IMAGE (name of the image under which cosign reaches the registry), COSIGN_INSECURE=1 (registry without
# HTTPS, for tests only), UPDATE_WAIT (seconds, default 180).
set -eu
# Git Bash on Windows would rewrite paths like /app/server into Windows paths.
export MSYS_NO_PATHCONV=1

cd "$(dirname "$0")"
# For Docker mounts: the Windows path under Git Bash, otherwise the normal one.
HERE="$(pwd -W 2>/dev/null || pwd)"
NEW="${1:-}"
[ -n "$NEW" ] || { echo "Usage: deploy/update.sh <version|stable|preview|security|base|file <archive>>, e.g. deploy/update.sh 1.0.0" >&2; exit 2; }
ENV_FILE="${ENV_FILE:-.env}"
COMPOSE="docker compose -f compose.yaml --env-file $ENV_FILE"
value() { sed -n "s/^$1=//p" "$ENV_FILE" | tail -n 1 | tr -d '\r'; }
step() { printf '\n== %s\n' "$1"; }

wait_ready() {
    want="$1"
    end=$(( $(date +%s) + ${UPDATE_WAIT:-180} ))
    while [ "$(date +%s)" -lt "$end" ]; do
        got=$($COMPOSE exec -T pakt /app/server healthcheck --ready 2>/dev/null | tr -d '\r' || true)
        [ "$got" = "$want" ] && return 0
        sleep 3
    done
    return 1
}

# PostgreSQL and Caddy: tags without a minor version (postgres:18, caddy:2) only get security updates when
# someone pulls again. Without this step a server would stay on the version of its setup.
base_images() {
    [ "${UPDATE_BASE:-1}" = "1" ] || return 0
    step "Bring PostgreSQL and Caddy to the latest state of their major version"
    before=$($COMPOSE exec -T db postgres --version 2>/dev/null | tr -d '\r' || true)
    if ! $COMPOSE pull -q db caddy; then
        echo "Note: PostgreSQL and Caddy images not pulled; Pakt keeps running unchanged." >&2
        return 0
    fi
    $COMPOSE up -d db caddy
    after=$($COMPOSE exec -T db postgres --version 2>/dev/null | tr -d '\r' || true)
    echo "PostgreSQL: ${before:-?} → ${after:-?}"
    wait_ready "$1" || echo "Note: Pakt is not answering yet after the database restart. Please check the logs." >&2
}

# Verify the signature of a file (cosign sign-blob: ECDSA P-256 over SHA-256, Base64). openssl is enough for this and
# needs no network; without openssl the cosign image takes over.
verify_file() {
    file="$1"; sig="$1.sig"
    [ -f "$sig" ] || { echo "Signature $sig is missing (it is in the download next to the archive). Aborted, nothing changed." >&2; exit 1; }
    if command -v openssl > /dev/null 2>&1; then
        tmp="$(mktemp)"
        base64 -d < "$sig" > "$tmp" 2>/dev/null || { rm -f "$tmp"; echo "Signature $sig is unreadable. Aborted." >&2; exit 1; }
        if ! openssl dgst -sha256 -verify cosign.pub -signature "$tmp" "$file" > /dev/null 2>&1; then
            rm -f "$tmp"; echo "Signature of $file is invalid. Aborted, nothing changed." >&2; exit 1
        fi
        rm -f "$tmp"
    else
        dir="$(cd "$(dirname "$file")" && (pwd -W 2>/dev/null || pwd))"
        docker run --rm -v "$HERE/cosign.pub:/cosign.pub:ro" -v "$dir:/f:ro" gcr.io/projectsigstore/cosign:v2.4.1@sha256:b03690aa52bfe94054187142fba24dc54137650682810633901767d8a3e15b31 \
            verify-blob --key /cosign.pub --insecure-ignore-tlog=true --signature "/f/$(basename "$sig")" "/f/$(basename "$file")" > /dev/null \
            || { echo "Signature of $file is invalid. Aborted, nothing changed." >&2; exit 1; }
    fi
    echo "Signature valid: $(basename "$file")"
}

IMAGE="$(value PAKT_IMAGE)"
OLD="$(value PAKT_VERSION)"
FROM_FILE=""
if [ "$NEW" = "file" ]; then
    FROM_FILE="${2:-}"
    [ -f "$FROM_FILE" ] || { echo "Usage: deploy/update.sh file <pakt-<version>-<architecture>.tar>" >&2; exit 2; }
    NEW="$(basename "$FROM_FILE" | sed -n 's/^pakt-\([0-9][0-9.]*[0-9]\(-[0-9A-Za-z.]*\)\{0,1\}\)-\(amd64\|arm64\)\.tar$/\1/p')"
    [ -n "$NEW" ] || { echo "File name not recognised (expected pakt-<version>-amd64.tar or -arm64.tar): $FROM_FILE" >&2; exit 2; }
fi
# "base" only pulls PostgreSQL and Caddy and needs no Pakt image source, so it also works on servers
# installed from the release archive (PAKT_IMAGE empty).
if [ "$NEW" = "base" ]; then
    base_images "$OLD"
    exit 0
fi
case "$NEW" in
    stable|preview|security)
        # The running version asks the update feed (PAKT_UPDATE_FEED).
        NEW=$($COMPOSE exec -T pakt /app/server latest-version "$NEW" | tr -d '\r' | tail -n 1)
        ;;
esac
# Only version numbers, nothing else from the feed reaches commands.
echo "$NEW" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' || { echo "Not a valid version: $NEW" >&2; exit 2; }
[ "$OLD" != "$NEW" ] || { echo "Version $NEW is already set." >&2; exit 0; }
# Without a registry (installed from the release archive, PAKT_IMAGE empty) the script cannot fetch the
# new images itself: Pakt is downloaded only as files of the GitHub release. Name the files and exit 3,
# so a nightly "update.sh security" run reports the pending update in its log instead of failing silently.
if [ -z "$IMAGE" ] && [ -z "$FROM_FILE" ]; then
    case "$(docker info --format '{{.Architecture}}' 2>/dev/null)" in
        aarch64|arm64) arch=arm64 ;;
        *) arch=amd64 ;;
    esac
    feed="$(value PAKT_UPDATE_FEED)"
    page="$(printf '%s' "$feed" | sed -n 's#^\(https://github\.com/[A-Za-z0-9._-]*/[A-Za-z0-9._-]*\)/releases/.*#\1/releases/tag/v#p')"
    {
        echo "Version $NEW is available (current: $OLD)."
        echo "Without a registry (PAKT_IMAGE empty in $ENV_FILE) this script does not fetch images itself."
        echo "Download from the GitHub release${page:+ $page$NEW}: pakt-$NEW-$arch.tar and pakt-$NEW-$arch.tar.sig"
        echo "(both into the same folder), then: deploy/update.sh file pakt-$NEW-$arch.tar"
    } >&2
    exit 3
fi
set_version() { sed -i "s/^PAKT_VERSION=.*/PAKT_VERSION=$1/" "$ENV_FILE"; }

if [ -n "$FROM_FILE" ]; then
    if [ -f cosign.pub ]; then
        step "Verify the signature of the archive"
        verify_file "$FROM_FILE"
    else
        echo "Note: deploy/cosign.pub is missing, signature is not verified."
    fi
    step "Load images from $(basename "$FROM_FILE")"
    docker load -i "$FROM_FILE"
    docker image inspect "pakt:$NEW" "pakt-backup:$NEW" > /dev/null 2>&1 \
        || { echo "The archive does not contain pakt:$NEW and pakt-backup:$NEW. Aborted, nothing changed." >&2; exit 1; }
    # If a registry name is set in .env, also provide the same images under that name.
    if [ -n "$IMAGE" ] && [ "$IMAGE" != "pakt" ]; then
        docker tag "pakt:$NEW" "$IMAGE:$NEW"
        docker tag "pakt-backup:$NEW" "$IMAGE-backup:$NEW"
    fi
else
step "Fetch image $IMAGE:$NEW"
docker pull "$IMAGE:$NEW"
docker pull "$IMAGE-backup:$NEW"

if [ -f cosign.pub ]; then
    step "Verify signature (cosign)"
    extra=""
    [ "${COSIGN_INSECURE:-0}" = "1" ] && extra="--allow-insecure-registry --allow-http-registry"
    check_image="${COSIGN_IMAGE:-$IMAGE}"
    # Private registry: cosign needs the same login as docker pull (docker login, /root/.docker).
    auth=""
    cfg="${DOCKER_CONFIG:-$HOME/.docker}"
    [ -f "$cfg/config.json" ] && auth="--user 0 -e DOCKER_CONFIG=/docker -v $cfg:/docker:ro"
    for ref in "$check_image:$NEW" "$check_image-backup:$NEW"; do
        # shellcheck disable=SC2086
        docker run --rm --network "${COSIGN_NETWORK:-bridge}" $auth -v "$HERE/cosign.pub:/cosign.pub:ro" gcr.io/projectsigstore/cosign:v2.4.1@sha256:b03690aa52bfe94054187142fba24dc54137650682810633901767d8a3e15b31 \
            verify --key /cosign.pub --insecure-ignore-tlog=true $extra "$ref" > /dev/null \
            || { echo "Signature of $ref is invalid or missing. Aborted, nothing changed." >&2; exit 1; }
        echo "Signature valid: $ref"
    done
else
    echo "Note: deploy/cosign.pub is missing, signature is not verified."
fi
fi

step "Backup before the update"
# backup.sh exits non-zero if the dump, the restore test or storing failed: never migrate without it.
$COMPOSE exec -T -e BACKUP_ONCE=1 backup sh /backup.sh \
    || { echo "Backup failed (see above). Aborted, Pakt keeps running unchanged on $OLD." >&2; exit 1; }

step "Check migrations on a copy"
$COMPOSE exec -T backup sh -c 'dropdb -w --if-exists pakt_update_check && createdb -w pakt_update_check && pg_dump -w -Fc "$PGDATABASE" | pg_restore -w --exit-on-error -d pakt_update_check'
APP_PW="$(value PAKT_APP_PASSWORD)"
OWNER_PW="$(value PAKT_OWNER_PASSWORD)"
if ! PAKT_VERSION="$NEW" $COMPOSE run --rm --no-deps \
    -e "PAKT_DATABASE_URL=postgres://bt_app:$APP_PW@db/pakt_update_check" \
    -e "PAKT_MIGRATION_URL=postgres://bt_owner:$OWNER_PW@db/pakt_update_check" \
    pakt migrate-only; then
    $COMPOSE exec -T backup dropdb -w --if-exists pakt_update_check || true
    echo "The migrations of $NEW fail on the copy. Aborted, nothing changed." >&2
    exit 1
fi
$COMPOSE exec -T backup dropdb -w --if-exists pakt_update_check

step "Switch to $NEW"
set_version "$NEW"
PAKT_VERSION="$NEW" $COMPOSE up -d pakt backup
if wait_ready "$NEW"; then
    base_images "$NEW"
    echo ""
    echo "Pakt $NEW is running (was $OLD)."
    exit 0
fi

step "$NEW is not answering: back to $OLD"
set_version "$OLD"
PAKT_VERSION="$OLD" $COMPOSE up -d pakt backup
if wait_ready "$OLD"; then
    echo "Back on $OLD. The database keeps the extensions of $NEW; $OLD runs with them." >&2
    echo "Log of the failed version: docker compose ... logs pakt" >&2
    exit 1
fi
echo "$OLD is not answering either. Please check the logs; for restoring see docs/operations.md." >&2
exit 1
