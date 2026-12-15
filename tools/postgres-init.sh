#!/bin/bash
# Runs once on the first start of the database container (docker-entrypoint-initdb.d).
# Creates two roles:
#   bt_owner  owns the database and schema, runs migrations
#   bt_app    may only read and write data, subject to row-level security
# After that, the service no longer needs the container's superuser.
set -eo pipefail

psql -v ON_ERROR_STOP=1 --username "$POSTGRES_USER" --dbname "$POSTGRES_DB" \
    -v db="$POSTGRES_DB" -v owner_pw="$PAKT_OWNER_PASSWORD" -v app_pw="$PAKT_APP_PASSWORD" <<'EOSQL'
CREATE ROLE bt_owner LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION PASSWORD :'owner_pw';
CREATE ROLE bt_app LOGIN NOSUPERUSER NOCREATEDB NOCREATEROLE NOREPLICATION NOBYPASSRLS PASSWORD :'app_pw';
ALTER DATABASE :"db" OWNER TO bt_owner;
REVOKE ALL ON DATABASE :"db" FROM PUBLIC;
GRANT CONNECT ON DATABASE :"db" TO bt_owner, bt_app;
ALTER SCHEMA public OWNER TO bt_owner;
REVOKE ALL ON SCHEMA public FROM PUBLIC;
GRANT USAGE ON SCHEMA public TO bt_app;
EOSQL
