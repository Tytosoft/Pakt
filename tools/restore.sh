#!/usr/bin/env bash
# Restores a backup into the local instance's database (overwrites all data!).
#   tools/restore.sh                                         lists the existing backups
#   tools/restore.sh --file pakt-2026-11-21-0230.dump.age --key ~/vault/backup-identity.txt --yes
#   tools/restore.sh --file pakt-2026-11-21-0230.dump --yes   (old, unencrypted backup)
# More options: --database, --volume, --service, --image (default: the local instance from build.sh).
# Procedure: stop the service, empty the database and fill it from the backup, start the service again.
# Encrypted backups (.age) need the private key from tools/backup-key.sh; it is mounted read-only
# into a short-lived container. After a total loss the master key also has to go
# back into the data volume (decrypt secret.key.age with the same key), otherwise the
# two-factor secrets are unreadable.
. "$(dirname "$0")/lib.sh"
file="" key="" yes=0
database="pakt-db" volume="pakt-backups" service="pakt" image="$BACKUP_IMAGE"
while [ $# -gt 0 ]; do
    case "$1" in
        --file) file="${2:?}"; shift ;;
        --key) key="${2:?}"; shift ;;
        --yes) yes=1 ;;
        --database) database="${2:?}"; shift ;;
        --volume) volume="${2:?}"; shift ;;
        --service) service="${2:?}"; shift ;;
        --image) image="${2:?}"; shift ;;
        *) fail "Unknown option $1" ;;
    esac
    shift
done

if [ -z "$file" ]; then
    exec "$ENGINE" run --rm --entrypoint sh -v "$volume:/backups:ro" "$image" -c \
        "ls -lh /backups/pakt-*.dump /backups/pakt-*.dump.age 2>/dev/null | grep . || echo 'No backups found.'"
fi
[[ "$file" =~ ^pakt-[0-9-]+\.dump(\.age)?$ ]] || fail "Please give only the file name, e.g. pakt-2026-11-21-0230.dump.age"
encrypted=0
[[ "$file" == *.age ]] && encrypted=1
if [ $encrypted = 1 ]; then
    [ -n "$key" ] || fail "Encrypted backup: please give --key <path to backup-identity.txt>."
    [ -f "$key" ] || fail "Key file $key not found."
fi
if [ $yes = 0 ]; then
    echo "This replaces ALL data in $database with the state from $file. Append --yes to run it."
    exit 1
fi

was_running=0
if running "$service"; then
    "$ENGINE" stop "$service" >/dev/null
    was_running=1
    echo "Service $service stopped."
fi
restart() {
    if [ $was_running = 1 ]; then "$ENGINE" start "$service" >/dev/null; echo "Service $service started again."; fi
}
trap restart EXIT

mounts=(-v "$volume:/backups:ro")
args=(restore "/backups/$file")
if [ $encrypted = 1 ]; then
    mounts+=(-v "$(docker_path "$(dirname "$key")"):/key:ro")
    args+=("/key/$(basename "$key")")
fi
# In the network of the database container with the superuser from db.env, as in production (tools/restore-db.sh):
# restore into a new database, check, then swap. The previous one stays as <name>_vor_<time>.
"$ENGINE" run --rm --network "container:$database" "${mounts[@]}" --env-file "$DLOCAL/db.env" -e PGHOST=127.0.0.1 -e TZ=Europe/Berlin \
    --entrypoint sh "$image" /restore-db.sh "${args[@]}" \
    || fail "Restore failed (wrong key or damaged file?). The database is unchanged."
echo "State from $file restored."
