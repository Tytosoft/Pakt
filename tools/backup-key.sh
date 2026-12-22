#!/usr/bin/env bash
# Key pair for encrypted backups (age).
#   tools/backup-key.sh          creates .local/backup-recipient.txt (public, for the server)
#                                and .local/backup-identity.txt (private, for decryption)
#   tools/backup-key.sh --show   prints the public key
# The private key does NOT belong on the server: after creating it, move it to a safe place
# (password manager, safe, encrypted USB stick) and delete it here. Without it, no backup can be
# restored. build.sh runs this script itself on first start.
. "$(dirname "$0")/lib.sh"
image="${IMAGE:-$BACKUP_IMAGE}"
recipient="$LOCAL/backup-recipient.txt"
identity="$LOCAL/backup-identity.txt"

if [ "${1:-}" = "--show" ]; then
    if [ -f "$recipient" ]; then cat "$recipient"; else echo "No key yet. Run without --show."; fi
    exit 0
fi
if [ -f "$recipient" ]; then
    echo "A key already exists ($recipient). Delete the file to replace it; older backups still need the old private key."
    exit 0
fi
mkdir -p "$LOCAL"
# age-keygen also writes the public key to stderr.
output="$("$ENGINE" run --rm --entrypoint age-keygen "$image" 2>&1)" || fail "age-keygen failed: $output"
secret="$(printf '%s\n' "$output" | grep -m1 '^AGE-SECRET-KEY-' | tr -d '\r' || true)"
public="$(printf '%s\n' "$output" | sed -n 's/.*public key: \(age1[0-9a-z]*\).*/\1/p' | head -n 1)"
[ -n "$secret" ] && [ -n "$public" ] || fail "Unexpected output from age-keygen."
printf '%s\n' "$public" > "$recipient"
(umask 077
 printf '%s\n' "# Pakt: private key for backups. Keep it safe, do not leave it on the server." \
     "# public key: $public" "$secret" > "$identity")
echo "Public key (for the server): $public"
warn "Private key: $identity  ->  move it to a safe place now and delete it here. Without it, no restore is possible."
