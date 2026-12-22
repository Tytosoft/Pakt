# Developing and testing Pakt

[Deutsche Version](de/development.md)

For anyone working on the source code. To just try Pakt, the steps in the [README](../README.md) are enough.

## Layout

```
crates/model    shared types and the access rules (run on the server and in the browser)
crates/server   service: Axum, PostgreSQL, sign-in, 2FA, permission checks, API, serves the interface
crates/ui       interface: Leptos compiled to WebAssembly; i18n/en.tsv holds the English texts
tools/          build environment (Docker), PostgreSQL roles, test instance, API and browser tests,
                backups (backup.sh, backup-key.sh, restore.sh), translation check (i18n-check.py),
                supply chain (supply-chain.sh: cargo-deny, SBOM, Trivy, cosign), agent signing (agent-sign.sh),
                accessibility (a11y-check.mjs with axe-core), overlaps and cut-off texts at several window
                widths (layout-check.mjs), all checks (check.sh).
                All scripts are bash and run on Linux and on Windows in Git Bash or WSL
tools/agent/    agent for AD, Entra ID, file servers and Exchange (PowerShell, runs inside the company network)
deploy/         production: Dockerfile, Compose with database, Pakt, backup and Caddy (HTTPS),
                update.sh (safe update with rollback)
CHANGELOG.md    changes per version; source for the display in Pakt and for the update feed
                (German translation: CHANGELOG.de.md)
docs/           features, security (threat model), operations, releases, API, retention, agent;
                German in docs/de/
```

## Building

Everything is built and run inside Linux containers; the host only needs **Docker** (or **Podman**) and **bash**:

- **Linux:** Docker Engine with the Compose plugin (e.g. `sudo pacman -S docker docker-compose` or
  `sudo apt install docker.io docker-compose-v2`), add your user to the `docker` group.
- **Windows:** Docker Desktop (Linux containers) and [Git for Windows](https://git-scm.com/download/win); run the
  commands in **Git Bash** (or in WSL). That way Smart App Control, which blocks self-compiled programs such as
  `trunk.exe`, does not get in the way either.
- **Podman instead of Docker (Linux):** works without root and without the `docker` group. The scripts take Docker if
  your user may use it, otherwise Podman; `PAKT_ENGINE=podman` or the word `podman` in `.local/engine` settles it. In
  the commands below, write `podman` instead of `docker`. Volumes are not shared between the two. So that containers
  started with `--detach` come back after a restart: `systemctl --user enable podman-restart.service` and
  `loginctl enable-linger`. Release images (`tools/supply-chain.sh` without `--quick`) and `tools/installer-e2e.sh`
  need Docker. In production Pakt runs with Docker ([operations.md](operations.md)).

Rust, trunk and Node.js are not needed on the host.

| Command | Purpose |
|---|---|
| `./build.sh` | build only |
| `./build.sh --serve` | build and start at http://127.0.0.1:8090 with sample data (`--detach` for background) |
| `./build.sh --serve --no-demo` | on a fresh database: start without sample data; the setup wizard opens (code: `docker exec pakt cat /data/setup-code.txt`) |
| `./build.sh --serve --reset` | start with a fresh database, **deletes all local data** |
| `./build.sh --credentials` | show the generated sign-in data |
| `tools/dev-admin.sh` | local only: account `admin` with password `admin` (run again after `--reset`) |
| `docker rm -f pakt` | stop |

`dev-admin.sh` writes the hash straight into the database, bypassing the minimum password length and the audit log.
Use it only for the local instance, which listens on 127.0.0.1 only. Database and keys live in the volume
`pakt-data`.

If you prefer building directly on the host (faster while developing): install Rust via `rustup` (toolchain from
`rust-toolchain.toml`, with target `wasm32-unknown-unknown`) and `trunk`, then run `cargo test -p model -p server`
and `trunk build --release` in `crates/ui`.

### Sample data

A holding with the subsidiaries "Beispiel Vertrieb GmbH" and "Beispiel Logistik GmbH", 16 people (including an external
contractor and a technical account), 8 roles with rules, two segregation-of-duties rules, a privileged permission, open
requests (one with a conflict, one with a question), a running recertification and a half-yearly schedule. A sample
agent has delivered a snapshot from AD, Entra ID, file server and Exchange with typical deviations (admin permission
without a request, missing group, account of a former employee, "Everyone" on a share, orphaned SID). The permissions of
the two new colleagues are still waiting for their IT tasks. Also included: costs on some licences, seven checklist
templates (laptop, access card, induction, safety briefing; exit interview, mailbox, return of devices), three questions
to managers for "My team" (laptop, company phone, access card) and issued keys, cards and a company phone, one return
already overdue.

Accounts (t.kraemer, p.lang, c.graf, e.kaya, m.fuchs and j.roth are linked to their people):

| Account | Account group | Level | 2FA |
|---|---|---|---|
| admin | – (administrator) | everything | optional |
| t.kraemer | Managers | Manage: sales company | required |
| p.lang | Managers | Manage: sales company | required |
| c.graf | Managers | Manage: accounting | required |
| e.kaya | Key users sales company | Request: sales company | required |
| personal | HR | Request: all companies | required |
| pruefer | Auditors | View: all companies, read audit log | optional |
| m.fuchs | IT operations, ERP support | no areas, carries out tasks | required |
| datenschutz | – | Data protection and read audit log: all companies | optional |
| j.roth | – | none; manager in purchasing, only sees "My team" | optional |

The sample data itself (names, groups) is in German. The passwords are generated at first start
(`./build.sh --credentials`).

## Tests

All tests run in containers against a separate test instance; a local instance stays untouched. The API test and the
translation check also need Python 3 (Linux: `python3`, Windows: `py`).

```sh
tools/check.sh unit            # unit tests (TOTP test vectors, encryption, passwords, levels in the tree, dates, CSV)
tools/check.sh api             # API test on port 8091 with Mailpit, Jira, SIEM and OpenID Connect stand-ins,
                                 # update feed and agent self-update; plus an empty instance (8092) for the wizard
tools/check.sh ui              # browser test (screenshots, passkey via virtual authenticator, English interface)
                                 # in the Playwright container on a fresh test stack
tools/check.sh a11y            # accessibility (WCAG 2.2 A/AA with axe-core) on a fresh test stack
tools/check.sh layout          # overlaps, cut-off texts, shifted table heads, 1024 to 1920 px, both languages, ditto
tools/check.sh i18n            # reports texts without an English entry
tools/check.sh all            # all of the above
tools/test-stack.sh              # only set up the test instance (http://127.0.0.1:8091)
tools/test-stack.sh --remove     # remove the test instance
tools/supply-chain.sh --quick  # dependency audit and SBOM; without --quick also image, Trivy scan,
                                 # checksums and cosign signature into release/<version>/
```

The agent is a Windows tool: the API test runs it in simulation mode only on Windows. On Linux those agent runs are
skipped; the agent API itself is still tested.

Not covered by automated tests: a real Active Directory, a real Microsoft tenant (an OpenID Connect test server is
used) and Exchange Online.
