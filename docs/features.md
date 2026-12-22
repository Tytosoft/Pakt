# Pakt in detail

[Deutsche Version](de/features.md)

This page describes in detail what Pakt can do and how it behaves. The quick overview and the steps to try it out are in
the [README](../README.md), installation and operation in [operations.md](operations.md).

## Access model

Areas form a tree: **company → subsidiary → area**. Accounts get a level per area, directly or through
**account groups**:

| Level | may |
|---|---|
| View | see people, permissions and requests in the area |
| Request | additionally request permissions and ask for removals |
| Manage | additionally change permissions directly, approve requests, resolve deviations |

A level applies to the area and everything below it; the highest one counts. Administrators see and manage everything
and maintain accounts, groups, areas, assignments and the permission catalogue under "Administration".

There are also **additional levels** for single tasks that do not open people's pages and requests. They also apply
downwards and can exist next to a level. In the database an additional level opens the areas only within the
transactions of the pages it is meant for.

| Additional level | may |
|---|---|
| Reports only | reports, CSV export and audit report of the area |
| Recertify only | see and decide recertifications in the area |
| Data protection | access reports under Art. 15 GDPR, status of retention periods |
| Read audit log | search and export the whole audit log |

## Overview

The start page is the overview, made of panels in a 12-column grid, laid out the way you know it from monitoring tools:

- **Time range** (7, 30 or 90 days, movable with `t ←` / `t →`) and the **variables** area, system and risk apply to all
  panels and are part of the address (`#uebersicht?zeitraum=7&system=ad&risiko=high`), so bookmarks and shared links
  show the same view. Refresh by hand (`d r`) or every 1 or 5 minutes.
- **Key figures** with history: open requests, requests older than three days (red above the threshold), open IT
  tasks, deviations, orphaned accounts, recertification progress.
- **Requests per day** (submitted and decided) with crosshair and table, **deviations per system**, **connector runs**
  of the last 24 hours as a state timeline (ok, warning, error, no run; the agent counts as silent after one hour
  without a delivery), **open requests**, schedule and **events** (audit log only for administrators and "Read audit
  log", otherwise only connector warnings).
- **Enlarge a panel** (`v` or the eye icon): requests with an **inspector** on the right (approval chain, questions,
  decision), `j`/`k` to move, `Enter` to open, `a` approve, `r` reject, `c` ask a question, `Esc` back.

The runs come from every delivery of the agent (per system, with error messages as warnings and missing systems as
errors) and from the ticket system polling runs; 30 days are kept (table `connector_runs`, no personal data). The
charts are inline SVG without a library and without `style` attributes.

## Access management

**People**
- Types: employees, **externals** (mandatory end date of at most one year, extended by a sponsor) and **technical
  accounts** (responsible person, purpose, email optional).
- Master data with personnel number, cost centre, location, contract type; **line manager as a link** to the person.
- **Import from HR** (CSV with semicolon or comma, matched by personnel number): preview first, then apply; roles follow
  their rules immediately.
- Joiners and leavers with dates, **suspension** for parental leave or long illness (permissions stay stored but do not
  apply).
- **Link an account to a person**: someone else always decides about your own permissions (no self-approval, no direct
  changes to yourself, no recertification of your own entries).

**Permissions and roles**
- **Permission catalogue** with target system, risk, owner, maximum duration; **privileged permissions** only by the
  hour (1 to 72 hours), after which the service removes them within five minutes.
- **Roles** with rules by area, person type, department, function, location, cost centre and contract type (several
  values per attribute combined with "or"; "and" between attributes). Changes are reconciled immediately and logged.
- **Role suggestions**: permissions that at least 60 % of a department hold directly can be created as a role or added
  to one.
- **Comparison** of two people; what is missing can be requested in one go.
- Time limits, segregation of duties (a conflict only as a confirmed exception), origin of every permission with a
  "Why?" chain.

**Requests and approvals**
- **Approval chain** per request: line manager, Manage in the area, owner, second person. Default: Manage in the area,
  the owner if set, a second person for high risk; adjustable per permission or role. If the owner is missing, cannot
  see the area or is affected personally, "Manage in the area" steps in.
- **New request**: select permissions and roles for a person by category (or as tiles or a table, "like a colleague",
  what is usual in the team, approval chain per entry) and submit them as one request from the request summary.
  Segregation-of-duties conflicts are resolved before submitting: leave one out, give up an existing one in the same
  request, or deliberately request an exception.
- **Batch requests** (several permissions, one reason, "Approve all"), **questions** on a request, **rejection only with
  a reason**, withdrawal.
- **Deputies** for up to three months: the deputy approves on your behalf, logged with both names.
- **Notifications** in Pakt (bell) and by email; Teams channel through a workflow webhook.
- **Deadlines and escalation**: reminder after 3 days, escalation to the administrators after 7 days (adjustable). Plus
  notices before time-limited permissions expire, before external access ends and before recertifications are due.

**IT tasks**
- Every change to the target state (request, role, time limit, leaver, recertification) becomes an **IT task**; a
  permission only counts as in effect once it is "done", until then it shows "IT task open". Outdated tasks are
  cancelled automatically.
- Adjustable per target system: **task in Pakt** for an account group (different per permission if needed, e.g. ERP
  support), **ticket** in Jira, Zammad, ServiceNow or OTRS/Znuny (the status comes back) or **automatically through the
  agent**.
- For leavers additionally "Disable accounts".

**Reconciliation** (from the agent's snapshots, see [agent.md](agent.md))
- **Actual without target** (adopt, have it removed, exception) and **effective target without actual** (carry out
  again).
- **Orphaned accounts**: accounts without a person, people without an account, accounts still active after leaving or
  during suspension.
- **Unused permissions** by group usage or last sign-in (adjustable threshold); request removal.
- **Folder tree with access paths**: per folder who has which level and through which groups (folder group →
  department group → account), or the other way round: which folders a person can reach. Only for the top company.
- **Folder permissions**: users directly in the ACL, "Everyone" and similarly broad groups, orphaned SIDs, missing
  target group.
- **Mailboxes**: full access, "send as", "send on behalf", covered or not.

**Everyday work**
- **My tasks**: everything waiting for the account on one page: approvals, recertifications, IT tasks, checklist items,
  permissions of your own people ending within 14 days and due returns; the count is shown in the navigation.
- **Filters and sorting**: people by status, area, type and role, sorted by name, area, joining or leaving date;
  requests by risk, system, period, sorted by age, waiting time or risk.
- **Saved views** per list, for yourself, one of your account groups or everyone; **export** of the rows shown as Excel
  or CSV (logged, formulas defused).
- **Bulk actions**: select people (also all filtered ones) and assign or remove a role at once, with reason and time
  limit; each person gets the same checks as individually, with a result per person.

**My team (managers)**
- Whoever is entered as **manager** of people sees only their own team and its permissions under "My team". Without
  further rights it stays at this one page; the server refuses everything else.
- **Report joiner** with questions to the manager (laptop, phone, card …), permissions "like" a colleague and free text
  for anything missing; **report leaver** with reason and "without notice". Request permissions or report them as "No
  longer needed".
- **Leaver file** for IT: IT's list, returns and all permissions to be removed, in one place to tick off.

**Devices and checklists**
- **Joiner and leaver checklists** from templates (Administration → Checklists): responsible account group, area and due
  date relative to the key date per item. The items appear on their own as soon as a joiner is due or a leaving date is
  planned, and disappear when the leaving is cancelled.
- **Keys, access cards and devices**: issue (with return date), take back, report as lost, retire. For a leaver each
  issued item adds a return item to the checklist; overdue returns appear among the tasks.
- **Costs**: cost per month in the permission catalogue (e.g. licences), in the report as totals per area and per
  permission.

**Control and evidence**
- **Recertification** per area, also **recurring** (quarterly, half-yearly, yearly) with reviewers (Manage in the area,
  line managers or owners) and reminders one week and three days before the deadline. **Recommendations** from usage
  in the target system, applicable in one go; "Not sure" passes the entry on to the next responsible person (at most
  three times).
- **Reports** with CSV export and an **audit report as PDF** (key figures, roles, recertifications, segregation of
  duties, exceptions, high risks, state of the audit chain, signature field).
- **Audit log** with hash chain: search by text, action and period, CSV export with a hash per entry.
- **Data protection**: access report under Art. 15 GDPR as JSON, **retention periods** with anonymisation, see
  [retention.md](retention.md).

**Help and accessibility**
- **Help** behind the "?" at the top right or the `?` key: at the top **"On this page"** (what the current page is
  about), below it the **terms** and all keyboard shortcuts; empty pages name the next step.
- **Keyboard**: menus and the choice of a person work with the arrow keys, Home, End, Enter and Esc.
- **WCAG 2.2 AA**: checked with axe-core on all main pages and dialogs, dark and light (`tools/a11y-check.mjs`, 0
  violations); skip link, messages through live regions, modal dialogs with focus and Esc, contrast in both themes,
  "reduced motion" is respected.

**Updates**
- **Ready-made, signed images** from a registry (`PAKT_IMAGE`, `PAKT_VERSION`); `tools/supply-chain.sh --registry …`
  builds, scans, pushes and signs them.
- **Release channels** stable and preview with a fixed support period, security updates for the previous series too
  ([releases.md](releases.md)).
- **`deploy/update.sh <version|stable|security|preview>`**: verify the signature, back up, test the migrations on a
  copy of the database, switch over, wait for the new version, roll back on failure. Migrations only extend (tested),
  so the previous version also runs with the newer schema.
- **Notice of new versions** through an update feed (`PAKT_UPDATE_FEED`, can be switched off): Administration →
  Operations, health check and one notification per version; security updates highlighted.
- **The agent updates itself**: only with a valid signature (ECDSA P-256) against the key in its configuration; Pakt
  shows outdated agents.

**Setup and integration**
- **Setup wizard** on first start (company and administrator, passkey, mail server, Microsoft), "Setup … % complete" on
  the overview, **self-check** before go-live (page and `server self-check`).
- **Settings in the program**: mail server, Teams, ticket system, Microsoft and deadlines with "Check connection".
- **Adopt the structure from AD** (Administration → Adopt existing): OUs as areas, accounts as people, groups as
  permissions including memberships; check first, then adopt, nothing twice.
- **Agent with a one-time code** and a signed installation package; remove **sample data** in one step.
- **Initial import** (Administration → Import): areas, permission catalogue and roles as CSV from Excel, preview first,
  then apply; known entries are updated, nothing is deleted. People via People → Import.
- **Programming interface with tokens** (Administration → Connectors → API access): keys `rgt_…` per account, read only
  or also writing, time-limited and revocable. A key acts with its account's levels; administration and your own
  account are never available through keys. See [api.md](api.md).
- **Language**: interface in German or English (My account → Appearance, or at the bottom of the sign-in page), applies
  to the account on every computer. Emails, tickets, the audit report, CSV exports and audit log entries stay in
  German.

### Notification settings

Easiest under **Administration → Settings**. As environment variables: add them to `.local/server.env` (read by
`build.sh`), then restart the service. Values saved in the program take precedence; `PAKT_SETTINGS_LOCKED=1` makes only
the variables count.

```
PAKT_BASE_URL=https://pakt.example.com
PAKT_SMTP_URL=smtp://user:password@mail.example.com:587?tls=required
PAKT_MAIL_FROM=pakt@example.com
PAKT_TEAMS_WEBHOOK=https://…            # workflow "Post to a channel when a webhook request is received"
PAKT_REMIND_DAYS=3
PAKT_ESCALATE_DAYS=7
```

Without a mail server notifications only appear in Pakt. Everyone maintains their email address under "My account",
administrators when linking account and person.

### Sign-in with Microsoft, ticket system, passkeys

```
# Entra ID: app registration (Web), redirect https://pakt.example.com/api/sso/callback
PAKT_OIDC_ISSUER=https://login.microsoftonline.com/<tenant ID>/v2.0
PAKT_OIDC_CLIENT_ID=…
PAKT_OIDC_CLIENT_SECRET=…
PAKT_OIDC_TRUST_MFA=1            # optional: the 2FA requirement always counts as met (if conditional access enforces MFA)

# ticket system for IT tasks (jira, zammad, servicenow, otrs)
PAKT_TICKET_SYSTEM=jira
PAKT_TICKET_URL=https://company.atlassian.net
PAKT_TICKET_USER=pakt@example.com   # Jira/ServiceNow: basic auth; empty: bearer token
PAKT_TICKET_TOKEN=…
PAKT_TICKET_QUEUE=IAM                 # Jira: project, Zammad: group, ServiceNow: assignment group, OTRS: queue
PAKT_TICKET_TABLE=sc_task             # ServiceNow only
PAKT_TICKET_POLL_SECS=300

# passkeys: domain taken from PAKT_BASE_URL; if different
PAKT_WEBAUTHN_RP_ID=pakt.example.com
PAKT_WEBAUTHN_ORIGINS=https://pakt.internal.example.com
```

Whether a target system is handled as a task, a ticket or through the agent is set by administrators under
**Administration → Connectors**. For OTRS/Znuny `PAKT_TICKET_URL` is the address of the web service
(…/nph-genericinterface.pl/Webservice/Pakt) with the operations `POST /Ticket` and `GET /Ticket/:TicketID`.

## Using Pakt

- `Ctrl+K`: search for people and pages; `1` to `9`: switch sections, `0`: administration, `?`: help for the page and
  terms; icon at the top left: collapse the navigation
- Overview: `d r`, `t ←`/`t →`, `v`, `j`/`k`, `Enter`, `a`, `r`, `c`, `Esc` (see above)
- Click on your own name: My account (password, 2FA and passkeys, sessions, appearance light/dark/system, language)
- Sun/moon at the top right: switch between light and dark; the choice applies to the account on every computer

## Security in detail

- **Passwords** with Argon2id (OWASP parameters), sign-in attempts throttled (5 per account, 25 per address in 15
  minutes), equal response time for unknown names.
- **Two-factor sign-in** according to RFC 6238 (authenticator app), every code works only once, 10 recovery codes
  (stored only as HMAC). The TOTP secret is stored encrypted (XChaCha20-Poly1305, bound to the account) in the database.
- **Mandatory 2FA** for all members of account groups with "2FA required". Everyone else, administrators included, sets
  it up voluntarily under "My account" (recommended there for administrators). Whoever joins such a group during a
  running session must set it up on the next click.
- **Passkeys** (WebAuthn, ES256 and RS256): Windows Hello, fingerprint or security key as a second factor instead of the
  code, or entirely without a password (then with PIN or biometrics on the device). Origin, domain, challenge (single
  use, five minutes), signature and counter are checked; only the public key is stored.
- **Sign-in with Microsoft** (Entra ID, OpenID Connect with PKCE): ID token with RS256 checked against the tenant's keys
  (issuer, audience, expiry, nonce), the flow bound to the browser. Accounts are linked by object ID, the first time by
  email. "Microsoft only" switches off the account's own password. The 2FA requirement counts as met if Entra confirms
  MFA (`amr`); otherwise Pakt asks for its own factor.
- **Leaving locks**: when a person leaves, their accounts in Pakt are locked and their sessions ended.
- **Sessions**: random 256-bit token, stored in the database only as a hash, cookie `HttpOnly` and `SameSite=Strict`
  (with HTTPS also `Secure` and `__Host-`), 30 minutes idle, at most 10 hours, new token after sign-in. "My account"
  lists all your sessions with device, address and sign-in method; end them one by one or everywhere.
- **First start** only with the setup code from the server; **secrets in the settings** encrypted and never part of a
  response.
- **Agent**: enrolment with a one-time code, its own key per agent (stored only as a hash, can be renewed at any time),
  read only or also allowed to carry out changes. Pakt never connects into the company network.
- **CSRF protection** through a value per session in the header `X-CSRF-Token`, plus an origin check.
- **Strict Content Security Policy** without `unsafe-inline`: exactly the start script is allowed, by its hash. No
  `style=` attributes, no `innerHTML` (even the QR code is drawn as an SVG path).
- **Permissions per area** are checked in the server on every request. Invisible people return 404, not 403.
- **Row-level security** in PostgreSQL as a second layer: the service works with the role `bt_app`, which neither owns
  tables nor may bypass RLS; every transaction names the account first. Migrations and maintenance run separately as
  `bt_owner`. People cannot be deleted, the audit log can only be read and appended to.
- **Four-eyes principle**: someone else always decides on your own requests. In administration, new administrators,
  revoked administrator roles, switching off the 2FA or passkey requirement, changed retention periods and sign-in with
  Microsoft only take effect once a second administrator confirms (Administration → Confirmations, expires after 7 days).
- **Passkey only** per account group: phishing-resistant sign-in; app codes and recovery codes do not count then, and
  Entra's MFA does not replace the passkey.
- **Renewed confirmation** before critical steps (administrator role, resetting two-factor, one-time password, API and
  agent keys, retention periods, networks, confirmations): after `PAKT_REAUTH_SECS` (default 10 minutes) a dialog asks
  for passkey, code or, only without a second factor, password, and then carries out the step.
- **Networks**: API keys, agents and administration can be restricted to address ranges; protection against locking
  yourself out, emergency exit `server admin-networks --clear`.
- **Audit log** append-only with a hash chain; administration shows whether the chain is intact. Forwarding to a SIEM
  (syslog according to RFC 5424 over TLS, TCP or UDP, webhook as JSON or Splunk HEC) and a daily anchor of the chain
  outside (SIEM, email); "Check against anchor" also exposes changes made with database access.
- **Supply chain**: cargo-deny (RustSec, licences, sources), bills of materials (CycloneDX), Trivy scan of the image,
  signed releases (cosign), `/.well-known/security.txt`. Threat model in [security.md](security.md).
- Keys separated by purpose, derived from `secret.key` (created on first start, readable only by the service).
- Fonts are local, no requests to third-party servers.

## Operation

- **Backup**: the container `pakt-backup` (image from `tools/Dockerfile.backup`) backs up the database daily
  (`pg_dump`, checked with `pg_restore --list`), restores a backup into a check database once a week as a test and then
  encrypts it with age, as well as the master key. The private key for decryption is not on the server:
  `tools/backup-key.sh` creates the pair (`build.sh` does it on first start), afterwards move
  `.local/backup-identity.txt` to a safe place. Retention 14 days, optionally a copy to a second target
  (`BACKUP_COPY_DIR`, `BACKUP_RCLONE_REMOTE`). Restore: `tools/restore.sh` (lists),
  `tools/restore.sh --file <file>.dump.age --key <private key> --yes`.
- **Health check** (Administration → Operations): database, maintenance, expiry of privileged permissions, backup,
  restore test, agents and ticket system. For monitoring `GET /health` (overall state, 503 on failure) and, with
  `Authorization: Bearer <PAKT_HEALTH_TOKEN>`, all checks. If something fails, administrators get a notification once a
  day.
- **Production** on a Linux or Windows server with Docker, x86_64 or ARM (arm64): `deploy/` (Compose with database,
  Pakt, backup and Caddy for HTTPS with Let's Encrypt or your own certificate). Step by step in
  [operations.md](operations.md).
- **Installation** with the installer `pakt-installer.sh` from the GitHub release or from the installation package
  (`pakt-deploy-<version>.zip` and `pakt-<version>-<amd64|arm64>.tar`): `deploy/server-setup.sh --archive …` sets up
  a fresh Debian or Ubuntu server (updates, firewall, Docker, Pakt with certificate); updates with
  `deploy/update.sh file …`, security updates automatically if you wish. The running version and available updates
  are shown at the bottom left of the navigation.
- **Free and open source** (AGPL-3.0): no limit on the number of people, every function is included.
- **Screen**: Pakt is designed for computers (from 1024 pixels wide), not for phones.
