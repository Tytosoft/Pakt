#!/usr/bin/env bash
# Builds the UI and server in a Linux container and optionally starts the service with PostgreSQL.
# Runs on Linux and on Windows in Git Bash or WSL; only bash and Docker or Podman are needed.
#   ./build.sh                     builds both
#   ./build.sh --serve             builds and starts at http://127.0.0.1:8090 (with sample data)
#   ./build.sh --serve --reset     like --serve, but with a fresh database (all data gone)
#   ./build.sh --serve --no-demo   without sample data (on a fresh database the setup wizard opens)
#   ./build.sh --serve --detach    starts in the background (restarts with the computer)
#   ./build.sh --serve --port 8095 different port
#   ./build.sh --credentials            shows the credentials generated on first start
# With --serve the daily backup runs alongside (container pakt-backup, volume
# pakt-backups, tools/backup.sh); status under Administration, tab Operations.
. "$(dirname "$0")/tools/lib.sh"

serve=0 reset=0 demo=1 detach=0 credentials=0 port=8090
while [ $# -gt 0 ]; do
    case "$1" in
        --serve) serve=1 ;;
        --reset) reset=1 ;;
        --no-demo) demo=0 ;;
        --detach) detach=1 ;;
        --credentials) credentials=1 ;;
        --port) port="${2:?--port needs a number}"; shift ;;
        -h|--help) sed -n '2,14p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
        *) fail "Unknown option $1 (help: ./build.sh --help)" ;;
    esac
    shift
done
[[ "$port" =~ ^[0-9]+$ ]] || fail "--port needs a number"

network="pakt-net"
database="pakt-db"
volumes=(
    -v "$DROOT:/src"
    -v pakt-target:/src/target
    -v pakt-cargo:/usr/local/cargo/registry
    -v pakt-trunk:/root/.cache
)

if [ $credentials = 1 ]; then
    exec "$ENGINE" run --rm -v pakt-data:/data "$BUILDER_IMAGE" cat /data/initial-credentials.txt
fi

# Generate the database credentials once (local only, not in the repository).
if [ ! -f "$LOCAL/db.env" ]; then
    mkdir -p "$LOCAL"
    super="$(new_secret)" owner="$(new_secret)" app="$(new_secret)"
    (umask 077
     printf '%s\n' "POSTGRES_USER=postgres" "POSTGRES_PASSWORD=$super" "POSTGRES_DB=pakt" \
         "PAKT_OWNER_PASSWORD=$owner" "PAKT_APP_PASSWORD=$app" > "$LOCAL/db.env"
     printf '%s\n' "PAKT_DATABASE_URL=postgres://bt_app:$app@$database/pakt" \
         "PAKT_MIGRATION_URL=postgres://bt_owner:$owner@$database/pakt" > "$LOCAL/server.env")
    echo "Database credentials created: $LOCAL"
fi

"$ENGINE" build -q -t "$BUILDER_IMAGE" -f "$DROOT/tools/Dockerfile.ui" "$DROOT/tools" >/dev/null \
    || fail "Build image could not be built. Is $ENGINE running?"
"$ENGINE" run --rm "${volumes[@]}" -w /src/crates/ui "$BUILDER_IMAGE" trunk build --release \
    || fail "UI: build failed"
"$ENGINE" run --rm "${volumes[@]}" -w /src "$BUILDER_IMAGE" cargo build --release -p server \
    || fail "Server: build failed"
give_back "$BUILDER_IMAGE" crates/ui/dist

[ $serve = 1 ] || exit 0

"$ENGINE" network inspect "$network" >/dev/null 2>&1 || "$ENGINE" network create "$network" >/dev/null
"$ENGINE" rm -f pakt pakt-backup >/dev/null 2>&1 || true
if [ $reset = 1 ]; then
    "$ENGINE" rm -f "$database" >/dev/null 2>&1 || true
    "$ENGINE" volume rm pakt-pg pakt-data pakt-backups >/dev/null 2>&1 || true
    echo "Database reset."
fi
if ! running "$database"; then
    "$ENGINE" rm -f "$database" >/dev/null 2>&1 || true
    "$ENGINE" run -d --name "$database" --network "$network" --restart unless-stopped \
        --env-file "$DLOCAL/db.env" \
        -v pakt-pg:/var/lib/postgresql \
        -v "$DROOT/tools/postgres-init.sh:/docker-entrypoint-initdb.d/10-rollen.sh:ro" \
        docker.io/library/postgres:18 >/dev/null || fail "PostgreSQL could not be started"
    echo "PostgreSQL 18 started (container $database, volume pakt-pg)."
fi

# Daily backup encrypted with age, with a restore test (immediately on first start).
# The first time the key pair is created: the public part stays here, the private one belongs in
# a safe place (see warning).
if "$ENGINE" build -q -t "$BACKUP_IMAGE" -f "$DROOT/tools/Dockerfile.backup" "$DROOT/tools" >/dev/null; then
    bash "$ROOT/tools/backup-key.sh" || warn "Backup key could not be generated."
    recipient="$(head -n 1 "$LOCAL/backup-recipient.txt" 2>/dev/null || true)"
    "$ENGINE" run -d --name pakt-backup --network "$network" --restart unless-stopped \
        --env-file "$DLOCAL/db.env" -e "PGHOST=$database" -e TZ=Europe/Berlin -e "BACKUP_AGE_RECIPIENT=$recipient" \
        -v pakt-backups:/backups -v pakt-data:/data:ro \
        "$BACKUP_IMAGE" >/dev/null || warn "Backup could not be started."
else
    warn "Backup image could not be built."
fi

if [ $detach = 1 ]; then mode=(-d --restart unless-stopped); else mode=(--rm); fi
echo "Pakt: http://127.0.0.1:$port"
if [ $detach = 0 ]; then
    echo "Stop with Ctrl+C. On the very first start the credentials appear in the log below; later use ./build.sh --credentials."
fi
"$ENGINE" run "${mode[@]}" --name pakt --network "$network" -p "127.0.0.1:$port:8080" \
    --env-file "$DLOCAL/server.env" \
    -v "$DROOT:/src:ro" -v pakt-target:/src/target:ro -v pakt-data:/data \
    -v pakt-backups:/backups:ro -e PAKT_BACKUP_DIR=/backups \
    -e PAKT_BIND=0.0.0.0:8080 -e PAKT_DATA=/data -e PAKT_DIST=/src/crates/ui/dist -e "PAKT_DEMO=$demo" \
    "$BUILDER_IMAGE" /src/target/release/server
if [ $detach = 1 ]; then
    echo "Running in the background. Log: $ENGINE logs pakt · credentials: ./build.sh --credentials · stop: $ENGINE rm -f pakt"
fi
