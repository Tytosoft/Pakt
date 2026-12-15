# Running Pakt in production

[Deutsche Version](de/operations.md)

This guide sets Pakt up on your own server: PostgreSQL, the service, the daily backup and Caddy as a reverse proxy with
HTTPS, all with Docker Compose. For development on your own machine use `build.sh` (see [development.md](development.md)).

## What runs

| Container | Task | Data |
|---|---|---|
| `db` | PostgreSQL 18 with two roles: `bt_owner` (schema, migrations) and `bt_app` (data only, under row-level security) | volume `pg` |
| `pakt` | service and interface on port 8080 in the internal network | volume `data`: master key `secret.key`, the setup code on first start |
| `backup` | daily backup encrypted with age, restore test and copy to a second target (`tools/backup.sh`, image from `tools/Dockerfile.backup`) | volume `backups` |
| `caddy` | HTTPS on port 443, forwards to Pakt, obtains certificates itself | volumes `caddy-data`, `caddy-config` |

Only ports 80 and 443 of Caddy are reachable from outside. The database and Pakt itself are only attached to the internal
Docker network.

## Requirements

| | |
|---|---|
| Server | Debian 12/13 or Ubuntu 22.04/24.04, x86_64 or ARM (arm64), 2 CPU, 4 GB RAM, 20 GB disk. On Windows Server a Linux VM. |
| Name | A DNS name for Pakt (not an IP address), e.g. `pakt.company.com`. On the internet Caddy gets the certificate from Let's Encrypt (ports 80 and 443 open). In the company network Caddy issues it with its own CA, or you use a company certificate. |
| Docker | Docker Engine with the Compose plugin. The installer sets it up if it is missing. |
| Download | The installer downloads everything itself. By hand you need `pakt-deploy-<version>.zip` and the archive `pakt-<version>-amd64.tar` or `-arm64.tar`, each with its `.sig`. |
| Workstations | Pakt is designed for computers (from 1024 pixels wide), not for phones. |

## Installation

### Quick start (Debian/Ubuntu)

As root on the server (or with `sudo`):

```sh
curl -fLO https://github.com/Tytosoft/Pakt/releases/latest/download/pakt-installer.sh
sudo bash pakt-installer.sh
```

The installer

1. checks that it reaches every address (GitHub: `github.com` and `release-assets.githubusercontent.com`, apt sources, Docker Hub, `download.docker.com` if Docker is missing)
   and asks for a proxy or the CA of the TLS inspection if needed,
2. downloads the installation package and the image archive to `/opt/pakt-download` and verifies both signatures before
   it unpacks anything,
3. unpacks to `/opt/pakt` and starts `deploy/server-setup.sh`, which asks the questions, sets up the server and
   starts Pakt with HTTPS.

At the end it prints the address and the setup code. Continue under "After the installation".

The installer speaks English; `--lang de` (or the environment variable `PAKT_LANG=de`) switches it to German. The
loader's own options are `--proxy`, `--proxy-ca` and `--lang`; it passes everything else on to
`deploy/server-setup.sh`. `sudo bash pakt-installer.sh --help` lists all options.

In a terminal the installer shows each step with an overall progress bar and colours; the output of the commands it
runs goes to `/var/log/pakt-installer.log` (readable by root only), and if a step fails the last lines are shown. In
logs, pipes and CI, with `NO_COLOR`, `TERM=dumb` or `--yes`, it prints one plain line per step instead.

### The questions

With a terminal the script asks for everything you did not give as an option. The default is in square brackets, and
Enter accepts it.

| Question | Choices |
|---|---|
| Where does the server stand? | Company network or internet. In the company network, firewall, SSH and time zone stay untouched. On the internet the script hardens the server (inbound firewall only the SSH port reported by `sshd -T`, 80 and 443; existing ufw rules are kept; fail2ban). |
| FQDN | The DNS name of Pakt, e.g. `pakt.company.com`. An IP address is not allowed. |
| TLS (company network only) | Internal CA (Caddy issues the certificate) or company certificate (you give the chain and the private key). On a publicly reachable server the script does not ask, Let's Encrypt applies there. |
| Port | Suggestion 443. If it is taken, the script suggests a free one. On the internet it is always 443. |
| Outgoing connections | The script first checks that the apt sources and Docker Hub are reachable. It checks apt sources with their own scheme and port, e.g. `http://mirror.corp.example:3142`. If not, it asks for a proxy. |
| Backup key | The script generates a key pair and has you confirm the private key, or you paste an existing `age1…` key. The private key is never written to a file or to the log. Keep it in your password manager. |
| Maintenance | Update packages now (default yes). Plus automatic security updates (unattended-upgrades, daily) and the reboot at 04:30 when an update requires it. Both are off in the company network (default no) and on for a public server (default yes). |
| SSH key (internet only, under maintenance) | Public SSH key for login. Leave it empty to skip the question. With a key the script disables password login, without one SSH stays unchanged. |

### Company network: proxy, TLS inspection, root certificate

If the servers need a proxy, give it to the loader or answer the question about it:

```sh
sudo bash pakt-installer.sh --proxy http://proxy.corp.example:3128 --proxy-ca /root/company-ca.pem
```

`--proxy-ca` is the CA of your TLS inspection (PEM). Better not to put credentials on the command line (visible in the
process list); enter them at the question. Write special characters in the password percent-encoded (`@` as `%40`).
The installer sets up the proxy like this:

- **apt:** `/etc/apt/apt.conf.d/95pakt-proxy`; sources reachable directly (internal mirror) are listed with `DIRECT`.
- **Docker:** a drop-in pointing to `/etc/pakt/docker-proxy.env` (mode 0600). Docker needs a restart for it; if other
  containers are running the script asks first, without a terminal it stops without changing anything.
- **Pakt:** `PAKT_PROXY` in `deploy/.env` (mail, Microsoft, tickets).
- **TLS inspection:** the CA is added to the system with `update-ca-certificates`.

**Internal CA.** With TLS using the internal CA, workstations trust the certificate only once they know the root
certificate. The installer puts it at `/opt/pakt/pakt-root-ca.crt`. Distribute it via GPO or MDM; to your own
computer, e.g. `scp root@pakt.company.com:/opt/pakt/pakt-root-ca.crt .`. Install it before the setup assistant:
passkeys work only with the root certificate, until then use an authenticator app.

### Automated installation

Without a terminal the installer asks nothing. The options and these defaults apply: `--location internet` with Let's
Encrypt, port 443, update packages, automatic security updates with a reboot at 04:30. In the company network automatic
updates and the reboot stay off until you set `--auto-updates yes` or `--auto-restart yes`, and the internal CA is the
default. An existing `deploy/.env` supplies values that take precedence over the defaults.

```sh
sudo bash pakt-installer.sh --location intranet --domain pakt.company.com --tls custom \
  --certificate /root/pakt.crt --cert-key /root/pakt.key --backup-key age1… --yes
```

`--dry-run` only asks and prints its decisions as `KEY=value`, without changing anything and without root. All
options (also `bash deploy/server-setup.sh --help`):

| Option | Effect |
|---|---|
| `--location intranet\|internet` | Internal network or publicly reachable server. Stored as `PAKT_ORT` in `deploy/.env`. |
| `--domain NAME` | FQDN of the instance. The DNS name must point to the server. No IP address. |
| `--tls internal\|custom\|letsencrypt` | Caddy's internal CA, your own certificate or Let's Encrypt. |
| `--tls-internal` | Old name for `--tls internal`. |
| `--certificate FILE`, `--cert-key FILE` | Certificate chain and private key (PEM) for `--tls custom`. |
| `--port N` | HTTPS port. Default 443. Always 443 on the internet. |
| `--backup-key AGE` | Public age key for the encrypted backup. |
| `--backup-key-generate` | Generate a key pair. Only with a terminal. |
| `--ssh-key "ssh-…"` | Public SSH key. Afterwards only key login is possible. Only with `--location internet`. |
| `--updates yes\|no` | Update packages now. Default yes. |
| `--auto-updates yes\|no` | Automatic security updates (unattended-upgrades, daily). Default: internet yes, except with `--updates no --auto-restart no`; company network no. |
| `--auto-restart yes\|no` | Reboot at 04:30 when a security update requires it. Default: internet yes, company network no. `yes` also turns on the automatic security updates. |
| `--proxy URL` | Outgoing HTTP(S) proxy. |
| `--proxy-ca FILE` | CA of the TLS inspection (PEM). |
| `--lang en\|de` | Language. Default English. |
| `--yes` | No confirmation before the start. |
| `--dry-run` | Only ask and check, print the decisions. |
| `--archive FILE` | Images from the download (`pakt-<version>-<amd64\|arm64>.tar`, signature `.sig` next to it). |
| `--image NAME`, `--version X.Y.Z` | Ready-made images from a registry instead of the archive. |
| `--registry-user NAME` | Log in to a private registry. The token comes as the first line on stdin. |
| `--source DIR` | Unpacked installation package. Default `/opt/pakt`. |
| `--rclone FILE`, `--rclone-target remote:path` | Copy the backup to a second destination. |
| `--no-firewall` | Do not touch the firewall. |

### Other systems and Windows Server

Pakt runs in Linux containers. On Windows Server set up a Linux VM (Debian 13 or Ubuntu 24.04, e.g. with Hyper-V)
and install inside it as above; the installer does not run on Windows.

On other Linux systems, or with the package already at hand, no loader is needed. Unpack the package to `/opt/pakt`,
put the archive and `.sig` next to it and run as root:

```sh
cd /opt/pakt
deploy/server-setup.sh --domain pakt.company.com --backup-key age1… --archive pakt-1.0.0-amd64.tar
```

Completely by hand (without the scripts):

1. Load the archive (verify the signature first, see below): `docker load -i pakt-1.0.0-amd64.tar`
2. `cp deploy/.env.example deploy/.env && chmod 600 deploy/.env` and fill in `PAKT_DOMAIN`, three passwords (letters and
   digits, at least 24 characters, e.g. `openssl rand -base64 36 | tr -dc 'A-Za-z0-9'`), `PAKT_HEALTH_TOKEN` for
   monitoring, `PAKT_VERSION=1.0.0` and `BACKUP_AGE_RECIPIENT`. `PAKT_IMAGE` stays empty.
3. The key pair for the backup is not created on the server: `docker run --rm --entrypoint age-keygen pakt-backup:1.0.0`.
   The line `# public key: age1…` goes into `BACKUP_AGE_RECIPIENT`. The line `AGE-SECRET-KEY-1…` is the private key:
   put it into a password manager, not on the server. Without it no backup can be read, not even by someone who has
   taken over the server.
4. Start (from source instead of the package: `up -d --build`):

   ```sh
   docker compose -f deploy/compose.yaml --env-file deploy/.env up -d
   ```

5. Read the setup code:

   ```sh
   docker compose -f deploy/compose.yaml --env-file deploy/.env exec pakt cat /data/setup-code.txt
   ```

   Only someone with access to the server can set Pakt up this way. The code is valid until the next start; Pakt deletes
   the file after setup.

**Check the signature.** Every file in the download is signed (`.sig`); the public key is `deploy/cosign.pub` in the
package. `deploy/server-setup.sh` and `deploy/update.sh` check it themselves; by hand:

```sh
base64 -d < pakt-1.0.0-amd64.tar.sig > /tmp/sig && openssl dgst -sha256 -verify deploy/cosign.pub -signature /tmp/sig pakt-1.0.0-amd64.tar
```

Without the wizard (automated installation) set `PAKT_ADMIN_BOOTSTRAP=1`: Pakt then creates the account `admin` with a
random password and writes it to `/data/initial-credentials.txt` (delete after noting it down). With `PAKT_DEMO=1` sample data
and its sign-in data go to the same file. Variables that are not in `deploy/compose.yaml` (such as
`PAKT_ADMIN_BOOTSTRAP`) must be added to the `environment` section of the `pakt` service. On Windows the scripts run in
Git Bash or WSL.

## After the installation

1. Open `https://<name>` and enter the setup code. The wizard creates the company and the first administrator, sets up a
   passkey and asks for mail server and Microsoft (both can be done later). "Setup … % complete" on the overview shows
   what is missing.
2. **Adopt the structure** (with agent): **Administration → Connectors → Create agent** ([agent.md](agent.md)),
   then **Administration → Adopt existing**: OUs as areas, accounts as people, groups as permissions. Without an agent use
   **Administration → Import** from Excel (CSV). A **standard package** (Microsoft 365 licences, portals, equipment) can be adopted.
3. **Secure it:** create a second administrator (only then does the four-eyes principle apply), put both into an account
   group with **Passkey only**, restrict administration under **Administration → Operations** to the company network or
   VPN ([security.md](security.md)). Accounts that administrators create get a start password that the person must
   change at the first sign-in.
4. **Before go-live:** **Administration → Setup → Check now** (see "Self-check"). Remove sample data under
   **Administration → Setup → Sample data**.

## Self-check

**Administration → Setup → Check now**, or on the server:

```sh
docker compose -f deploy/compose.yaml --env-file deploy/.env exec pakt /app/server self-check
```

It checks time (against the database and the outside), address, DNS, HTTPS and certificate, mail server, ticket system,
Microsoft and agents, the permissions of the database role (row-level security, append-only audit log), the audit chain,
backup and restore test, initial passwords, administrators and their second factor, sample data, credential files and the
version. The command exits with 1 if something fails and with 0 for "ok" or hints only; the page says what to do for each
point.

## Settings in the program

Administrators maintain mail server, Teams, ticket system, Microsoft and deadlines under **Administration → Settings**.
Changes take effect immediately, without a restart.

- Passwords and keys are stored in the database encrypted with the master key and are never shown again. If the target
  (server, address, tenant) changes, the secret must be entered again, so nobody can have a stored password sent to a
  foreign server.
- **Check connection** for each integration; the mail server can send a test email.
- Changes to sign-in with Microsoft are confirmed by a second administrator.
- Order: stored in the program, otherwise environment variable. "Back to environment variables" deletes the stored section.
  `PAKT_SETTINGS_LOCKED=1` locks the page; then only the variables apply.

| Variable | Meaning |
|---|---|
| `PAKT_SMTP_URL`, `PAKT_MAIL_FROM` | e.g. `smtp://user:password@mail.example.com:587?tls=required` and the sender |
| `PAKT_TEAMS_WEBHOOK` | workflow webhook of a Teams channel |
| `PAKT_TICKET_SYSTEM`, `PAKT_TICKET_URL`, `PAKT_TICKET_USER`, `PAKT_TICKET_TOKEN`, `PAKT_TICKET_QUEUE`, `PAKT_TICKET_TABLE` | `jira`, `zammad`, `servicenow` or `otrs`; queue = Jira project, Zammad group, ServiceNow assignment group or OTRS queue; table for ServiceNow only |
| `PAKT_OIDC_ISSUER`, `PAKT_OIDC_CLIENT_ID`, `PAKT_OIDC_CLIENT_SECRET` | Entra ID: `https://login.microsoftonline.com/<tenant>/v2.0`, app registration (Web) with redirect `https://<domain>/api/sso/callback` |
| `PAKT_OIDC_TRUST_MFA` | `1`: the 2FA requirement always counts as met (if conditional access enforces MFA) |
| `PAKT_REMIND_DAYS`, `PAKT_ESCALATE_DAYS` | reminder and escalation of open requests (3 and 7) |
| `PAKT_WEBAUTHN_RP_ID`, `PAKT_WEBAUTHN_ORIGINS` | passkeys under a domain other than `PAKT_BASE_URL` |

## Removing sample data

**Administration → Setup → Sample data** removes in one step what the sample data created (people, roles, permissions,
requests, accounts, agent). Real data stays; if something real depends on a sample entry (e.g. a person in an area), that
entry stays too and is named. The audit log stays complete. Make a backup first; only the backup can undo this step.

## Updating

| What | Command |
|---|---|
| new version from the download | `deploy/update.sh file pakt-<version>-amd64.tar` |
| version from a registry | `deploy/update.sh stable` (or `preview`, a version such as `1.0.1`) |
| only the security update of your series | `deploy/update.sh security` |
| only PostgreSQL and Caddy | `deploy/update.sh base` |

Every update backs up first, rehearses the migrations on a copy of the database and rolls back to the previous version
on its own if something fails. Details follow below.

Versions, channels and support periods: [releases.md](releases.md). The running version, and for administrators any
available update, is shown at the bottom left of the navigation.

**From the download.** Put the new version's archive and signature on the server, then:

```sh
deploy/update.sh file pakt-1.0.0-amd64.tar
```

The script checks the signature (with `openssl`, offline), loads the images and then does the same as below from step 2:
backup, test run of the migrations, switch-over, rollback on failure.

Without a registry (`PAKT_IMAGE` empty, which is how the installer sets things up) `stable`, `preview`, `security` and
a version number do not fetch images: they only ask the update feed, name the files of the GitHub release
(`pakt-<version>-<architecture>.tar` and `.sig`) if there is a newer version and exit with code 3 without changing
anything. Install it with `deploy/update.sh file …`. `deploy/update.sh base` works without a registry as well.

**Security updates automatically.** With images from a registry, `deploy/update.sh security` fetches only the security
update of the installed series and ends without changes if there is none; suitable for a nightly cron job (as root):

```sh
0 3 * * * cd /opt/pakt/deploy && ./update.sh security >> /var/log/pakt-update.log 2>&1
```

Without a registry the same job only reports a pending security update (code 3, file names in the log); install it
by hand with `deploy/update.sh file …`.

**From source:**

```sh
git pull
docker compose -f deploy/compose.yaml --env-file deploy/.env exec -e BACKUP_ONCE=1 backup sh /backup.sh
docker compose -f deploy/compose.yaml --env-file deploy/.env up -d --build
```

Migrations run automatically at start.

**With ready-made images.** Once images have been published to a registry (`tools/supply-chain.sh --registry …`), set
`PAKT_IMAGE` (e.g. `ghcr.io/company/pakt`) and `PAKT_VERSION` in `deploy/.env`, place `cosign.pub` from the release at
`deploy/cosign.pub` and compare its content by a second route. Then:

```sh
deploy/update.sh stable        # or: security (security fix of your series), preview, a version such as 1.0.1
```

The script

1. pulls the images `pakt` and `pakt-backup` of the new version and verifies their signature with cosign (only a notice
   without `cosign.pub`),
2. makes a backup right away (encrypted, with restore test); if the backup or the restore test fails it stops without
   changing anything,
3. copies the database to `pakt_update_check` and runs the migrations of the new version there (`server migrate-only`);
   if that fails it stops without changing anything,
4. switches over and waits until the new version answers (`server healthcheck --ready`, 180 seconds by default),
5. then pulls PostgreSQL and Caddy again, within their major version (`postgres:18`, `caddy:2`), and restarts them with
   the new image (switch off with `UPDATE_BASE=0`),
6. switches back to the previous version if the new one does not answer.

**Only PostgreSQL and Caddy** (security updates of these images, without a new Pakt version):

```sh
deploy/update.sh base
```

Tags without a minor version only get security updates when they are pulled again; without this step a server would stay
on the PostgreSQL version it was set up with. The self-check reports an outdated version (section database, "PostgreSQL
version"). As of 2026-11-26: at least 18.7 (security update of 2026-11-12 with 52 CVEs, including CVE-2026-6460).

The way back works because migrations only **extend** the schema (new tables and columns, nothing is dropped or renamed;
a test checks this on every build). The previous version therefore also runs with the newer database and says so in the
log. Dropping and renaming come one release later at the earliest ("expand/contract"). Restoring a backup is only
necessary if data was damaged.

On Windows Server the script runs inside the Linux VM that also runs Pakt; it only needs `docker` and `sh`.

**Notice of new versions.** With `PAKT_UPDATE_FEED` (address of `update.json` from the release) Pakt asks once a day for new
versions. Only `pakt/<version>` in the user agent is sent. **Administration → Operations** shows what is new, the health
check warns about security updates and administrators get one notification per version. Switch off with
`PAKT_UPDATE_CHECK=0`.

**Agents** update themselves, see [agent.md](agent.md#self-update).

## Backup

The `backup` container backs up daily at `BACKUP_TIME` (default 02:30) with `pg_dump` and checks every backup. Once a week it
restores the fresh backup into a throw-away database. It then encrypts it with [age](https://age-encryption.org) for
`BACKUP_AGE_RECIPIENT` and stores it as `pakt-<time>.dump.age`; the master key lies next to it as `secret.key.age`, never in
plain text. Backups older than `BACKUP_KEEP_DAYS` (default 14) are deleted. The first backup runs on first start.

**Administration → Operations** shows the status (backup, encryption, copy, restore test). If something fails or the last backup is older than 26 hours, all
administrators get a notification once a day.

**Second target.** Against disk failure or a lost server the container copies every new backup:

- `BACKUP_COPY_DIR`: a mounted folder, e.g. an SMB or NFS share (add it as a volume of the `backup` service). The
  container runs as root but without the `DAC_OVERRIDE` capability: the folder must be owned by or writable for root
  (uid 0)
- `BACKUP_RCLONE_REMOTE`: a target for rclone, e.g. `s3:company-backup/pakt`, with access data in `deploy/backup.env`
  (`RCLONE_CONFIG_S3_TYPE=s3`, `RCLONE_CONFIG_S3_PROVIDER=…`, `RCLONE_CONFIG_S3_ACCESS_KEY_ID=…`,
  `RCLONE_CONFIG_S3_SECRET_ACCESS_KEY=…`, `RCLONE_CONFIG_S3_ENDPOINT=…`)

Copies are encrypted like the original, so the second target does not need to be particularly trustworthy. The
container deletes old copies after the same period.

Back up now:

```sh
docker compose -f deploy/compose.yaml --env-file deploy/.env exec -e BACKUP_ONCE=1 backup sh /backup.sh
```

The command backs up once, tests the restore and exits; the container keeps backing up on schedule.

## Restore

You need the private key (`AGE-SECRET-KEY-1…`) from the safe, e.g. as `/root/pakt-key.txt` (delete it again afterwards).

1. List backups: `docker compose ... exec backup ls -lh /backups`
2. Stop the service: `docker compose ... stop pakt`
3. Restore (replaces all data):

   ```sh
   docker compose -f deploy/compose.yaml --env-file deploy/.env run --rm -v /root/pakt-key.txt:/key:ro \
     --entrypoint sh backup /restore-db.sh restore /backups/pakt-2026-11-21-0230.dump.age /key
   ```

   The script first restores into a new, empty database (in one transaction), checks it and only then swaps the
   databases. If anything fails, the running database is left unchanged. The previous database is kept as
   `pakt_vor_<time>`; drop it once everything is fine (the output shows the command).

4. After a total loss also decrypt the master key and put it back:

   ```sh
   docker compose ... run --rm -v /root/pakt-key.txt:/key:ro --entrypoint sh backup -c 'age -d -i /key /backups/secret.key.age' > secret.key
   docker compose ... cp secret.key pakt:/data/secret.key && rm secret.key
   ```

5. Start the service: `docker compose ... start pakt`

For the local development instance use
`tools/restore.sh --file <file>.dump.age --key <path to the private key> --yes`; there `build.sh` creates the key
pair on first start (`.local/backup-identity.txt`, move it to a safe place afterwards).

## Monitoring

- `https://<domain>/health` answers without sign-in with the overall status (`ok`, `warn`, `fail`) and HTTP 503 on `fail`.
  That is enough for simple monitoring tools (Uptime Kuma, PRTG, Zabbix).
- With `Authorization: Bearer <PAKT_HEALTH_TOKEN>` all individual checks are included: database, hourly maintenance,
  expiry of privileged permissions, backup, encryption, copy, restore test, agents, ticket system and forwarding to the
  SIEM.
- The `pakt` container has its own health check (`docker ps` shows `healthy`/`unhealthy`). "unhealthy" means a check
  fails; details under **Administration → Operations**.

Example:


```sh
curl -s -H "Authorization: Bearer $PAKT_HEALTH_TOKEN" https://pakt.example.com/health
```

## Audit log to a SIEM

Every audit entry goes to the configured targets in order; if one is down, Pakt catches up later (status under
**Administration → Operations**).

| Variable | Meaning |
|---|---|
| `PAKT_SIEM_SYSLOG` | `tls://siem.example.com:6514` (RFC 5424 over TLS, RFC 5425), `tcp://…` or `udp://…` in the internal network |
| `PAKT_SIEM_CA` | optional: path to a PEM file with the SIEM's own certificate authority |
| `PAKT_SIEM_WEBHOOK` | `https://…`: list of events as JSON (fields `id`, `time`, `actor`, `action`, `detail`, `hash`) |
| `PAKT_SIEM_WEBHOOK_HEADER` | e.g. `Authorization: Splunk 0000-…` |
| `PAKT_SIEM_FORMAT` | `json` (default) or `hec` for the Splunk HTTP Event Collector |
| `PAKT_ANCHOR_MAIL` | addresses (comma-separated) that receive the daily anchor of the audit chain by email |

Syslog uses the facility `authpriv`, failures with severity `warning`, everything else `notice`; the structured data
`[pakt@32473 id="…" actor="…" hash="…"]` carries number, actor and hash. Microsoft Sentinel and Graylog accept syslog via
the Azure Monitor agent or a syslog input.

Once a day an entry `protokoll_anker` records number and hash of the latest entry; it goes to the SIEM and to
`PAKT_ANCHOR_MAIL`. Under **Reports → Audit log → Check against anchor** Pakt shows whether the chain still matches
such an anchor. Anyone with
database access who rewrites entries and recalculates all hashes is still exposed this way.

## Security in operation

- Only Caddy is reachable from outside; that is why `PAKT_TRUST_PROXY=1` is set (client address from
  `X-Forwarded-For`). Remove it if you publish Pakt without Caddy.
- Pakt sets HSTS, CSP and cookies with `Secure` and `__Host-` as soon as `PAKT_BASE_URL` starts with `https://`.
- Install updates of the host and Docker regularly; update the other images with `docker compose ... pull`.
- Other systems only get access through API keys ([api.md](api.md)); keys and agents can be restricted to networks.
- Administration can be restricted to networks under **Administration → Operations** (company network, VPN). If you
  lock yourself out: `docker compose ... exec pakt /app/server admin-networks --clear`.
- Critical steps require a fresh confirmation (`PAKT_REAUTH_SECS`, default 600 seconds).
- Contact for security reports via `PAKT_SECURITY_CONTACT` (shown at `/.well-known/security.txt`).
- Verifying releases: [security.md](security.md#supply-chain); `deploy/update.sh` checks the signature of the images
  itself when `deploy/cosign.pub` is present.
