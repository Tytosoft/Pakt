#!/usr/bin/env bash
# Only for the local development instance (http://127.0.0.1:8090): sets the password "admin" for the
# account "admin" so you can always log in the same way while testing. Creates the account if missing.
#   tools/dev-admin.sh                          after ./build.sh --serve (run again after --reset too)
#   tools/dev-admin.sh --database bt-test-db    the same for the test instance
#   tools/dev-admin.sh --user name --password secret
# Writes directly to the database, bypassing the 12-character minimum length; no audit log entry is
# created. Never use against an instance with real data or one that is reachable from outside.
. "$(dirname "$0")/lib.sh"
database="pakt-db" user="admin" password="admin"
while [ $# -gt 0 ]; do
    case "$1" in
        --database) database="${2:?}"; shift ;;
        --user) user="${2:?}"; shift ;;
        --password) password="${2:?}"; shift ;;
        *) fail "Unknown option $1" ;;
    esac
    shift
done

running "$database" || fail "Database container $database is not running. Start ./build.sh --serve first."
[[ "$user" =~ ^[a-z0-9._-]{1,64}$ ]] || fail "Invalid username."

# Argon2id hash in PHC format (OWASP parameters as in the service); the service reads the parameters from the hash.
# The password is passed as an environment variable, not as part of a command.
hash="$("$ENGINE" run --rm -e "DEV_PASSWORD=$password" docker.io/library/python:3.13-alpine@sha256:b47659d21a60135f52f162f9a9234784dcef99bdbaf6cd57c8486bfd0eddb29d sh -c \
    "pip install -q --disable-pip-version-check --root-user-action=ignore argon2-cffi >/dev/null 2>&1 && python -I -c 'import os, argon2; print(argon2.PasswordHasher(time_cost=2, memory_cost=19456, parallelism=1).hash(os.environ[\"DEV_PASSWORD\"]))'" \
    | tr -d '\r')" || true
[[ "$hash" == '$argon2id$'* ]] || fail "Could not create the hash."

# Hash and name as psql variables: psql quotes them safely itself.
sql="$(cat <<'SQL'
INSERT INTO accounts (username, display_name, password_hash, is_admin) VALUES (:'user', 'Administrator', :'hash', true)
ON CONFLICT (username) DO UPDATE SET password_hash = EXCLUDED.password_hash, is_admin = true, active = true, sso_only = false;
DELETE FROM login_failures;
SQL
)"
printf '%s\n' "$sql" | "$ENGINE" exec -i "$database" psql -U postgres -d pakt -v ON_ERROR_STOP=1 -q \
    -v "user=$user" -v "hash=$hash" >/dev/null || fail "Could not set the password."
echo "Account $user with password $password ready ($database)."
