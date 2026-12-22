#!/usr/bin/env bash
# Signs the agent (tools/agent/pakt-agent.ps1) for self-update, and its install script.
#   tools/agent-sign.sh     signs; on first run the key pair (ECDSA P-256) is created
# Result: pakt-agent.ps1.sig and pakt-agent-install.ps1.sig (signatures, Base64) and tools/agent/update-key.txt
# (public key, Base64 of X||Y). The public key goes into every agent's configuration as "updateKey"; the agent
# only accepts new versions whose signature matches. The private key lives in .local/agent-signing.pem and, like
# the cosign key, belongs to whoever builds releases, not on the server: that way even a compromised Pakt
# server cannot distribute a foreign agent.
# Re-sign after every change to the agent (tools/supply-chain.sh does this itself).
# The agent itself stays PowerShell: it runs at the operator's site on a Windows server (AD, Exchange).
. "$(dirname "$0")/lib.sh"
agent_dir="$ROOT/tools/agent"
dagent_dir="$DROOT/tools/agent"
mkdir -p "$LOCAL"
# openssl comes from the build image (normally built by build.sh); in CI it is missing during a release.
"$ENGINE" image inspect "$BUILDER_IMAGE" >/dev/null 2>&1 \
    || "$ENGINE" build -q -t "$BUILDER_IMAGE" -f "$DROOT/tools/Dockerfile.ui" "$DROOT/tools" >/dev/null \
    || fail "Could not build the build image $BUILDER_IMAGE."

if [ ! -f "$LOCAL/agent-signing.pem" ]; then
    "$ENGINE" run --rm -v "$DLOCAL:/k" "$BUILDER_IMAGE" sh -c \
        "umask 077 && openssl ecparam -name prime256v1 -genkey -noout -out /k/agent-signing.pem" >/dev/null \
        || fail "Could not create the agent key pair."
    give_back "$BUILDER_IMAGE" .local/agent-signing.pem
    echo "New key pair: .local/agent-signing.pem (secret)."
fi
public="$("$ENGINE" run --rm -v "$DLOCAL:/k:ro" "$BUILDER_IMAGE" sh -c \
    "openssl ec -in /k/agent-signing.pem -pubout -outform DER 2>/dev/null | tail -c 64 | base64 -w0" | tr -d '\r')"
[ -n "$public" ] || fail "Could not read the public key."
printf '%s\n' "$public" > "$agent_dir/update-key.txt"
for name in pakt-agent.ps1 pakt-agent-install.ps1; do
    signature="$("$ENGINE" run --rm -v "$DLOCAL:/k:ro" -v "$dagent_dir:/a:ro" "$BUILDER_IMAGE" sh -c \
        "openssl dgst -sha256 -sign /k/agent-signing.pem /a/$name | base64 -w0" | tr -d '\r')"
    [ -n "$signature" ] || fail "Signing $name failed."
    printf '%s\n' "$signature" > "$agent_dir/$name.sig"
done
version="$(sed -n "s/^\$Version = '\([0-9.]*\)'.*/\1/p" "$agent_dir/pakt-agent.ps1" | head -n 1)"
echo "Agent $version signed. Public key (updateKey): $public"
