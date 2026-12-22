#!/usr/bin/env bash
# Own test instance next to the normal one: containers bt-test, bt-test-db, bt-test-mail (Mailpit),
# bt-test-setup (empty instance for the setup wizard), bt-test-tickets (Jira substitute) and bt-test-oidc
# (OpenID Connect test server instead of Entra ID), volumes bt-test-pg and bt-test-data.
# Ports: 8091 Pakt, 8092 setup, 8025 mailbox, 8098 tickets, 8097 login.
# Every call starts with a fresh database and sample data.
# The normal instance (pakt, port 8090) and its data stay untouched.
# Prerequisite: ./build.sh once (server built, .local/db.env and .local/server.env present).
#   tools/test-stack.sh            Create a fresh test instance.
#   tools/test-stack.sh --remove   Remove the test instance.
. "$(dirname "$0")/lib.sh"

"$ENGINE" rm -f bt-test bt-test-setup bt-test-db bt-test-mail bt-test-tickets bt-test-oidc bt-test-backup bt-test-siem >/dev/null 2>&1 || true
"$ENGINE" volume rm bt-test-pg bt-test-data bt-test-setup-data bt-test-backups bt-test-backup-copy >/dev/null 2>&1 || true
if [ "${1:-}" = "--remove" ]; then
    "$ENGINE" network rm bt-test-net >/dev/null 2>&1 || true
    echo "Test instance removed."
    exit 0
fi
[ -f "$LOCAL/server.env" ] || fail "$LOCAL/server.env is missing. Run ./build.sh first."
"$ENGINE" network inspect bt-test-net >/dev/null 2>&1 || "$ENGINE" network create bt-test-net >/dev/null

"$ENGINE" run --rm -v "$DROOT:/src" -v pakt-target:/src/target -v pakt-cargo:/usr/local/cargo/registry -w /src \
    "$BUILDER_IMAGE" cargo build --release -p server --target-dir /src/target/test \
    || fail "Server for the test instance: build failed"
server_bin=/src/target/test/release/server

"$ENGINE" run -d --name bt-test-mail --network bt-test-net --network-alias mailpit -p "127.0.0.1:8025:8025" docker.io/axllent/mailpit:v1.21 >/dev/null
"$ENGINE" run -d --name bt-test-tickets --network bt-test-net -p "127.0.0.1:8098:8080" \
    -v "$DROOT/tools/mock-ticket.py:/m/mock-ticket.py:ro" docker.io/library/python:3.13-alpine@sha256:b47659d21a60135f52f162f9a9234784dcef99bdbaf6cd57c8486bfd0eddb29d python -I /m/mock-ticket.py >/dev/null
# SIEM substitute: syslog over TCP and webhook; status at http://127.0.0.1:8099/stats.
"$ENGINE" run -d --name bt-test-siem --network bt-test-net -p "127.0.0.1:8099:8080" -e "PAKT_VERSION=$(pakt_version)" \
    -v "$DROOT/tools/mock-siem.py:/m/mock-siem.py:ro" docker.io/library/python:3.13-alpine@sha256:b47659d21a60135f52f162f9a9234784dcef99bdbaf6cd57c8486bfd0eddb29d python -I /m/mock-siem.py >/dev/null
# Login with Microsoft: test server that issues a token for t.kraemer without asking (with MFA).
mkdir -p "$LOCAL"
cat > "$LOCAL/oidc-test.json" <<'JSON'
{"interactiveLogin":false,"tokenCallbacks":[{"issuerId":"entra","tokenExpiry":300,"requestMappings":[{"requestParam":"client_id","match":"pakt-test","claims":{"sub":"sub-kraemer","oid":"oid-kraemer","tid":"tid-test","email":"t.kraemer@example.com","preferred_username":"t.kraemer@example.com","amr":["pwd","mfa"],"aud":["pakt-test"]}}]}]}
JSON
"$ENGINE" run -d --name bt-test-oidc --network bt-test-net -p "127.0.0.1:8097:8080" \
    -v "$DLOCAL/oidc-test.json:/oidc.json:ro" -e JSON_CONFIG_PATH=/oidc.json \
    ghcr.io/navikt/mock-oauth2-server:2.1.10 >/dev/null

# The server expects the database under the name from .local/server.env.
"$ENGINE" run -d --name bt-test-db --network bt-test-net --network-alias pakt-db \
    --env-file "$DLOCAL/db.env" -v bt-test-pg:/var/lib/postgresql \
    -v "$DROOT/tools/postgres-init.sh:/docker-entrypoint-initdb.d/10-rollen.sh:ro" docker.io/library/postgres:18 >/dev/null
# Backup as in operation; backs up immediately on first start and tests the restore.
# Encrypted backup with its own test key and a copy into a second folder.
"$ENGINE" build -q -t "$BACKUP_IMAGE" -f "$DROOT/tools/Dockerfile.backup" "$DROOT/tools" >/dev/null
test_key="$("$ENGINE" run --rm --entrypoint age-keygen "$BACKUP_IMAGE" 2>&1 | tr -d '\r')"
test_recipient="$(printf '%s\n' "$test_key" | sed -n 's/.*public key: \(age1[0-9a-z]*\).*/\1/p' | head -n 1)"
printf '%s\n' "$test_key" | grep '^AGE-SECRET-KEY-' > "$LOCAL/test-backup-identity.txt"
"$ENGINE" run -d --name bt-test-backup --network bt-test-net --env-file "$DLOCAL/db.env" \
    -e PGHOST=pakt-db -e TZ=Europe/Berlin -e "BACKUP_AGE_RECIPIENT=$test_recipient" -e BACKUP_COPY_DIR=/copy \
    -v bt-test-backups:/backups -v bt-test-backup-copy:/copy -v bt-test-data:/data:ro \
    --cap-drop ALL --cap-add DAC_READ_SEARCH --security-opt no-new-privileges:true \
    --entrypoint sh "$BACKUP_IMAGE" -c "sleep 25; sh /backup.sh" >/dev/null
"$ENGINE" run -d --name bt-test --network bt-test-net -p "127.0.0.1:8091:8080" \
    --env-file "$DLOCAL/server.env" \
    -v "$DROOT:/src:ro" -v pakt-target:/src/target:ro -v bt-test-data:/data \
    -v bt-test-backups:/backups:ro -e PAKT_BACKUP_DIR=/backups -e PAKT_HEALTH_TOKEN=test-health-token-0123456789 -e PAKT_REAUTH_SECS=3600 -e PAKT_SECURITY_CONTACT=mailto:security@example.com \
    -e PAKT_SIEM_SYSLOG=tcp://bt-test-siem:6514 -e PAKT_SIEM_WEBHOOK=http://bt-test-siem:8080/hook -e "PAKT_SIEM_WEBHOOK_HEADER=Authorization: Bearer siem-test" \
    -e PAKT_ANCHOR_MAIL=anker@example.com -e PAKT_UPDATE_FEED=http://bt-test-siem:8080/update.json -e PAKT_AGENT_DIR=/src/tools/agent \
    -e PAKT_BIND=0.0.0.0:8080 -e PAKT_DATA=/data -e PAKT_DIST=/src/crates/ui/dist -e PAKT_DEMO=1 \
    -e PAKT_SMTP_URL=smtp://mailpit:1025 -e PAKT_MAIL_FROM=pakt@example.com -e PAKT_BASE_URL=http://127.0.0.1:8091 \
    -e PAKT_WEBAUTHN_RP_ID=localhost -e PAKT_WEBAUTHN_ORIGINS=http://localhost:8080,http://localhost:8091 \
    -e PAKT_TICKET_SYSTEM=jira -e PAKT_TICKET_URL=http://bt-test-tickets:8080 -e PAKT_TICKET_USER=pakt -e PAKT_TICKET_TOKEN=testtoken \
    -e PAKT_TICKET_QUEUE=IAM -e PAKT_TICKET_POLL_SECS=3 \
    -e PAKT_OIDC_ISSUER=http://bt-test-oidc:8080/entra -e PAKT_OIDC_CLIENT_ID=pakt-test -e PAKT_OIDC_CLIENT_SECRET=secret \
    "$BUILDER_IMAGE" $server_bin >/dev/null
wait_log bt-test "hört auf" 80 || warn "bt-test is still not ready after 80 seconds ($ENGINE logs bt-test)."

# Second, empty instance without sample data for the setup wizard (port 8092, own database).
for statement in "CREATE DATABASE setup_wizard OWNER bt_owner" "REVOKE ALL ON DATABASE setup_wizard FROM PUBLIC" \
                 "GRANT CONNECT ON DATABASE setup_wizard TO bt_owner, bt_app"; do
    "$ENGINE" exec bt-test-db psql -U postgres -q -c "$statement" >/dev/null
done
"$ENGINE" exec bt-test-db psql -U postgres -d setup_wizard -q -c "ALTER SCHEMA public OWNER TO bt_owner" \
    -c "REVOKE ALL ON SCHEMA public FROM PUBLIC" -c "GRANT USAGE ON SCHEMA public TO bt_app" >/dev/null
tr -d '\r' < "$LOCAL/server.env" | sed 's#/pakt$#/setup_wizard#' > "$LOCAL/setup-test.env"
"$ENGINE" run -d --name bt-test-setup --network bt-test-net -p "127.0.0.1:8092:8080" --env-file "$DLOCAL/setup-test.env" \
    -v "$DROOT:/src:ro" -v pakt-target:/src/target:ro -v bt-test-setup-data:/data \
    -e PAKT_BIND=0.0.0.0:8080 -e PAKT_DATA=/data -e PAKT_DIST=/src/crates/ui/dist -e PAKT_BASE_URL=http://127.0.0.1:8092 -e PAKT_REAUTH_SECS=3600 \
    -e PAKT_WEBAUTHN_RP_ID=localhost -e PAKT_WEBAUTHN_ORIGINS=http://localhost:8080,http://localhost:8092 -e PAKT_AGENT_DIR=/src/tools/agent \
    "$BUILDER_IMAGE" $server_bin >/dev/null
wait_log bt-test-setup "hört auf" 30 || warn "bt-test-setup is still not ready after 30 seconds."
echo "Test instance: http://127.0.0.1:8091 · test: python3 -I tools/api-test.py"
