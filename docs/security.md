# Security of Pakt

[Deutsche Version](de/security.md)

Pakt manages who may access what. Whoever takes over Pakt can give themselves permissions or cover their tracks. Therefore:
every privilege as tight as possible, critical steps protected twice, and whatever happens anyway stays traceable. This
document describes threats, protective measures and what administrators should do. Please report vulnerabilities in Pakt itself
privately via GitHub, see [SECURITY.md](../SECURITY.md). `/.well-known/security.txt` of an installation (variable
`PAKT_SECURITY_CONTACT`) names the contact of whoever runs it.

## What is protected

| Asset | Why it matters |
|---|---|
| Target permissions, roles, approvals | changing them changes access in AD, Entra ID, file servers and Exchange (through the agent) |
| Audit log | evidence for audits (ISO 27001, NIS2) and investigations; must stay complete and unchanged |
| Sign-in data | password hashes, two-factor secrets (encrypted with the master key), passkeys, sessions |
| Keys | master key `secret.key`, API and agent keys (stored as hashes only), private backup key |
| Personal data | master data, reasons, access reports (Art. 15 GDPR); retention periods in [retention.md](retention.md) |

## Who attacks

1. **From outside over the network**: guessing passwords, stealing sessions, phishing for codes, vulnerable dependencies.
2. **Signed-in users with too much curiosity**: reading other areas, extending their own permissions.
3. **An administrator whose account was taken over or who acts maliciously.**
4. **Whoever reaches the server or the database** (operating system, backups, database access).
5. **The supply chain**: manipulated dependencies or images.

## Protective measures

### Sign-in
- Argon2id passwords, throttled failures (per account and per address), equal response time for unknown names.
  Every attempt counts before the password or code is checked, so many simultaneous requests cannot slip past the
  limit. Argon2 runs at most as often in parallel as the server has cores (against exhausting memory and threads).
- Second factor by authenticator app or passkey, mandatory per account group. **Passkey only** admits passkeys exclusively
  (phishing-resistant according to BSI and NIS2): app codes and recovery codes do not count and Entra ID's MFA does not replace the passkey.
- Sessions: token stored as a hash only, cookie `HttpOnly`, `SameSite=Strict`, with HTTPS `Secure` and `__Host-`; 30 minutes
  idle or 10 hours at most, CSRF value for every changing request.

### Critical steps
- **Renewed confirmation**: granting or revoking administrator, resetting two-factor, one-time passwords, creating API and
  agent keys, changing agents, group members, area permissions and additional levels, retention periods, administration
  networks, four-eyes confirmations. In your own account as well: adding or removing a passkey, setting up an
  authenticator app, a new email address, linking with Microsoft. This way nobody with a stolen session cookie can set up
  a permanent sign-in method of their own. If the last sign-in or confirmation is
  older than `PAKT_REAUTH_SECS` (default 600 s), Pakt asks again for passkey, code or (only without a second factor) password.
- **Four eyes in administration**: new administrators, revoked administrator roles, switching off a 2FA or passkey
  requirement and changed retention periods only take effect once a second administrator confirms. The same applies to a
  **newly created administrator account** (a normal account until confirmed) and to the Microsoft sign-in settings. Whoever
  requested it or is affected cannot confirm. With a single administrator the change applies immediately (and is logged),
  so small installations do not block themselves. The same goes for **removing a member** from a group with a 2FA or
  passkey requirement; such groups cannot be deleted while they have members.
- **First start**: only someone who knows the setup code (log or file in the data folder) creates the first administrator.
  The code works once and attempts are throttled; afterwards the wizard is closed.
- **Settings in the program**: secrets are encrypted and never part of a response; a changed target requires the secret
  again. `PAKT_SETTINGS_LOCKED=1` takes maintenance out of the program entirely.
- **Networks**: API keys, agents and administration can be restricted to networks, with protection against locking yourself
  out; emergency exit on the server: `server admin-networks --clear`.

### Sign-in with Microsoft
- Authorization code with PKCE, `state` bound to the browser, nonce; ID token RS256 only, issuer, audience and expiry
  checked.
- Linking by email address (only if switched on) does not apply to guest accounts, not to addresses whose domain the
  tenant has not verified (claim `xms_edov`, switch it on in Entra as an optional claim in the ID token), and never to
  administrators: Entra does not verify the `email` claim ("nOAuth"). Administrators link deliberately under My account →
  Security.

### Agents
- A system belongs to the agent that delivered it first; another agent only takes over once an administrator deactivates
  or deletes the previous one. Pakt accepts task results only from the responsible agent.

### Data and permissions
- Two database roles: `bt_owner` (schema) and `bt_app` (data only). Row-level security in PostgreSQL limits every query to
  the account's areas, even if a route contains a mistake.
- Nobody decides on their own requests or changes their own permissions directly. This includes the detour via one's own
  person record: function, area, exit, suspension, manager (only "Request") and return lists are always changed by someone
  else, also by CSV import. Otherwise a role with a rule could hand out a right without approval.
- Roles with a rule take no high-risk and no privileged rights; high-risk roles keep the second person in the approval chain.
- Keys of administrator accounts are read only. An account with a start password reaches data only after changing it
  (except sign-in with Microsoft and sample data).
- Deciding a request locks it (`FOR UPDATE`), so two simultaneous decisions cannot skip a step.
- Strict Content Security Policy (no inline scripts except the hashed start script, no `style` attributes),
  `X-Frame-Options: DENY`, origin check on changing requests.
- Teams notifications and Jira tickets never show user text (reasons, names) as a link.
- Without the monitoring key `/health` only reports the overall state, no version.
- Administration networks: from outside them an administrator counts as a normal account, in the service and in
  row-level security. A stolen admin cookie opens neither the administration nor all areas there.
- Caddy rejects slow headers (15 s) and requests over 80 MB.

### Evidence
- Audit log as a hash chain: every entry contains the hash of the previous one; the operating role may only append.
- Forwarding to a SIEM (syslog over TLS or webhook) and a daily **anchor** outside Pakt (SIEM, email). **Check against anchor** shows
  whether the chain still matches, which also exposes someone with database access who recalculates all hashes.

### Backup
- Daily, encrypted with age for a public key. The private key is with the administrator, not on the server; the master key
  is only stored encrypted in the backup folder.
- Copy to a second target (folder or rclone), weekly restore test.

## Supply chain

`tools/supply-chain.sh` checks before every release:

1. **cargo-deny** (`deny.toml`): known vulnerabilities from the RustSec database, yanked versions, licences, crates.io as the
   only source. Exceptions carry a reason and review date in `deny.toml`.
2. **Bills of materials (SBOM)** in CycloneDX format for the crates (`cargo cyclonedx`) and the image (Trivy).
3. **Trivy** scans the production image; fixable HIGH or CRITICAL findings stop the release. The image installs the base
   image's security updates when built and runs as its own user without root.
4. **Signature**: checksums (`SHA256SUMS`) and all files are signed with cosign; with `--registry` the images are pushed and
   signed there. `deploy/update.sh` verifies this signature before every update.
5. **Agent**: `tools/agent-sign.sh` signs agent and installation script with a separate key. Agents only accept new versions
   with a valid signature; the installation package is verified before copying. New agents enrol with a one-time code and
   their key never leaves the machine (see [agent.md](agent.md)). Someone who has taken over the Pakt server could however replace the whole package
   including the key file: on first installation compare `update-key.txt` with the key from the release.

Updates never lose the way back: migrations only extend the schema (test `migrations_only_expand`).

Verify a release (in the release folder):

```sh
cosign verify-blob --key cosign.pub --insecure-ignore-tlog=true --signature SHA256SUMS.sig SHA256SUMS
sha256sum -c SHA256SUMS
docker load -i pakt-<version>-amd64.tar     # on ARM servers: pakt-<version>-arm64.tar
```

The tarball contains the image as `pakt:<version>` (what `deploy/compose.yaml` expects with `PAKT_VERSION=<version>`)
and as `pakt:<version>-<arch>`. Images from the registry are a list for x86_64 and ARM; cosign signed the list and every
image in it, so `cosign verify` with name and version checks on both architectures.

The public key `cosign.pub` must reach the recipient by a second route (e.g. in the repository), not only next to the
release.

## Known residual risks

| Risk | Assessment |
|---|---|
| An administrator with access to server and database | can change data; the external anchor and the SIEM reveal it but do not prevent it |
| Only one administrator | the four-eyes principle only applies from two active administrators |
| Loss of the private backup key | backups are then unreadable; keep the key in two places |
| Accounts without a second factor | renewed confirmation by password only; set "Passkey only" for administrators |
| Agent in the company network | acts with its service account's permissions; restrict the key to the agent's network, read only if possible |
| Linking by email address | without `xms_edov` in the token Pakt trusts members of the tenant; switch on the optional claim or leave linking by address off |
| PostgreSQL without current security updates | tags without a minor version; `deploy/update.sh` (or `base`) pulls again, the self-check reports a backlog. The operating role may not create any (not even temporary) objects; this limits vulnerabilities such as CVE-2026-6460 |
| OTRS/Znuny as ticket system | Pakt signs in once per polling run with `POST /Session`; afterwards only the short-lived session ID is in the address (as the interface requires). Create an account just for Pakt |
| RUSTSEC-2023-0071, RUSTSEC-2026-0387 | concern secret keys in `rsa` and `crypto-bigint`; Pakt only verifies signatures with public values (see `deny.toml`) |

## Recommendations for operation

- At least two administrators, both in an account group with **Passkey only**.
- Restrict administration to the company network or VPN, API keys and agents to their networks.
- Connect a SIEM and send `PAKT_ANCHOR_MAIL` to a mailbox outside IT administration
  (e.g. information security or internal audit).
- Keep the private backup key in two places, set up a second backup target, practise a full restore once a year.
- Only install releases after `cosign verify-blob`.
