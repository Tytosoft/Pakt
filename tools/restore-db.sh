#!/bin/sh
# Restore a Pakt backup. Runs in the backup image (tools/Dockerfile.backup)
# as /restore-db.sh, with the database superuser (PGHOST, PGUSER/POSTGRES_USER, PGPASSWORD/POSTGRES_PASSWORD).
#
#   restore-db.sh restore <backup> [<private age key>]
#       replaces the database POSTGRES_DB with the state from the backup (.dump or .dump.age)
#   restore-db.sh check <backup> [<private age key>]
#       restores on a trial basis into a database of its own, counts and deletes it again (weekly test in backup.sh)
#
# Procedure when restoring, so that an error never leaves half the data:
#   1. new, empty database <DB>_restore with the same roles and rights as postgres-init.sh
#   2. restore the backup there in ONE transaction (owner and rights as in the original)
#   3. check (tables, migrations); only then swap: the previous database is then called
#      <DB>_vor_<time> and is kept until someone deletes it
# `pg_restore --clean` fails on partitioned tables (log) and aborts in the middle of dropping without a transaction;
# hence this way. The service (container pakt) must be stopped while restoring.
set -eu

mode="${1:-}"
file="${2:-}"
key="${3:-}"
case "$mode" in restore|check) ;; *) echo "Usage: restore-db.sh restore|check <backup> [<key>]" >&2; exit 2 ;; esac
[ -f "$file" ] || { echo "Backup $file not found." >&2; exit 1; }

export PGUSER="${PGUSER:-${POSTGRES_USER:-postgres}}"
export PGPASSWORD="${PGPASSWORD:-${POSTGRES_PASSWORD:-}}"
# Do not print notices like "does not exist, skipped", but do print warnings and errors.
export PGOPTIONS="${PGOPTIONS:-} -c client_min_messages=warning"
db="${POSTGRES_DB:-${PGDATABASE:-pakt}}"
app="${PAKT_DB_APP_ROLE:-bt_app}"
q() { psql -X -v ON_ERROR_STOP=1 -d postgres -tAc "$1"; }
qd() { psql -X -v ON_ERROR_STOP=1 -d "$1" -tAc "$2"; }

# Roles and owner as in the running database (postgres-init.sh: bt_owner owns, bt_app works).
owner="$(q "SELECT pg_get_userbyid(datdba) FROM pg_database WHERE datname = '$db'")"
[ -n "$owner" ] || owner=bt_owner
for role in "$owner" "$app"; do
    [ "$(q "SELECT count(*) FROM pg_roles WHERE rolname = '$role'")" = 1 ] || { echo "Role $role is missing (postgres-init.sh)." >&2; exit 1; }
done

if [ "$mode" = check ]; then target="pakt_restore_check"; else target="${db}_restore"; fi
q "DROP DATABASE IF EXISTS \"$target\"" >/dev/null
q "CREATE DATABASE \"$target\" OWNER \"$owner\"" >/dev/null
qd "$target" "ALTER SCHEMA public OWNER TO \"$owner\"; REVOKE ALL ON SCHEMA public FROM PUBLIC; GRANT USAGE ON SCHEMA public TO \"$app\"" >/dev/null
cleanup() { [ "${keep:-0}" = 1 ] || q "DROP DATABASE IF EXISTS \"$target\"" >/dev/null 2>&1 || true; }
trap cleanup EXIT

# Restore: all or nothing.
case "$file" in
    *.age)
        [ -n "$key" ] && [ -f "$key" ] || { echo "Encrypted backup: please give the private key." >&2; exit 1; }
        age -d -i "$key" "$file" | pg_restore --single-transaction --exit-on-error -d "$target"
        ;;
    *) pg_restore --single-transaction --exit-on-error -d "$target" "$file" ;;
esac

tables="$(qd "$target" "SELECT count(*) FROM pg_tables WHERE schemaname = 'public'")"
migration="$(qd "$target" "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success")"
persons="$(qd "$target" "SELECT count(*) FROM persons")"
[ "$tables" -ge 20 ] && [ "$migration" -gt 0 ] || { echo "Backup incomplete: $tables tables, migration $migration." >&2; exit 1; }
echo "Restored: $tables tables, migration $migration, $persons people."
[ "$mode" = check ] && exit 0

# Swap. Terminate connections to the previous database (the service should already be stopped).
old="${db}_vor_$(date +%Y%m%d_%H%M%S)"
# From here on never clean up: the restored database is the new state.
keep=1
q "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname IN ('$db', '$target') AND pid <> pg_backend_pid()" >/dev/null
if [ "$(q "SELECT count(*) FROM pg_database WHERE datname = '$db'")" = 1 ]; then
    q "ALTER DATABASE \"$db\" RENAME TO \"$old\"" >/dev/null
fi
q "ALTER DATABASE \"$target\" RENAME TO \"$db\"" >/dev/null
q "REVOKE ALL ON DATABASE \"$db\" FROM PUBLIC; GRANT CONNECT ON DATABASE \"$db\" TO \"$owner\", \"$app\"" >/dev/null
echo "Database $db replaced. The previous state is in $old; delete it as soon as everything is fine:"
echo "  DROP DATABASE \"$old\";"
