<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/banner-dark.png">
  <img alt="Pakt: who may do what in your company, and why" src="docs/images/readme/banner-light.png">
</picture>

<p align="center">
  <a href="https://github.com/Tytosoft/Pakt/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/Tytosoft/Pakt?style=flat-square&color=6a55f0&label=release"></a>
  <a href="LICENSE"><img alt="Licence: AGPL-3.0" src="https://img.shields.io/badge/licence-AGPL--3.0-6a55f0?style=flat-square"></a>
  <a href="https://github.com/Tytosoft/Pakt/actions/workflows/checks.yml"><img alt="Checks" src="https://img.shields.io/github/actions/workflow/status/Tytosoft/Pakt/checks.yml?style=flat-square&label=checks"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-axum%20%2B%20Leptos-555?style=flat-square&logo=rust">
  <img alt="PostgreSQL 18" src="https://img.shields.io/badge/PostgreSQL-18-555?style=flat-square&logo=postgresql&logoColor=white">
  <img alt="x86_64 and ARM" src="https://img.shields.io/badge/runs%20on-x86__64%20%7C%20ARM-555?style=flat-square">
</p>

<p align="center">
  <a href="#try-it-on-your-own-machine"><b>Try it</b></a> ·
  <a href="#install-it-in-your-company"><b>Install</b></a> ·
  <a href="docs/features.md"><b>Features</b></a> ·
  <a href="docs/operations.md"><b>Operations</b></a> ·
  <a href="CHANGELOG.md"><b>Changelog</b></a> ·
  <a href="README.de.md"><b>Deutsch</b></a>
</p>

<br>

Sooner or later almost every company runs into the same awkward question: **who is actually allowed to do what
here, and why?** Who can open the finance share, who reads the sales mailbox, who still has an account although
they left in spring? In most small and mid-sized companies the answers live in spreadsheets, old emails and the heads
of two or three people.

Pakt puts them in one place. People request access, the right people approve it, IT sets it up, and an agent checks
that Active Directory, Entra ID, the file servers and Exchange really look the way Pakt says they should. A year later
you can still show who approved what.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/overview-dark.png">
  <img alt="The Pakt overview with open decisions, key figures and deviations per system" src="docs/images/readme/overview-light.png">
</picture>

## What you can do with it

<table>
  <tr>
    <td width="50%" valign="top">
      <img alt="Requesting access with a cart" src="docs/images/readme/catalogue.png">
      <h3>Request access like an order</h3>
      Pick folders, groups, licences or whole roles from a catalogue, put them in a cart and send them off with a
      reason. Pakt shows up front who has to approve and flags segregation-of-duties conflicts before you submit.
    </td>
    <td width="50%" valign="top">
      <img alt="Open requests with their approval chain" src="docs/images/readme/requests.png">
      <h3>Approve in a clear chain</h3>
      Area manager, owner, a second person for risky access. Everyone gets an email or a Teams message, and nobody
      can approve their own request. Only once IT has set it up does a permission count as in effect.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img alt="Reconciliation of Active Directory, Entra ID, file server and Exchange Online" src="docs/images/readme/sync.png">
      <h3>See what is really configured</h3>
      A small agent in your network reads AD, Entra ID, file shares and Exchange Online. Access without a request,
      orphaned accounts and "Everyone" on a share show up as deviations you can work through.
    </td>
    <td width="50%" valign="top">
      <img alt="A person with permissions grouped by type and the reason for each" src="docs/images/readme/person.png">
      <h3>Know why someone has something</h3>
      Every permission on a person carries its origin: a role, a direct approval, a time-limited exception. Click it
      and Pakt tells you who granted it.
    </td>
  </tr>
</table>

<img alt="Reports with segregation of duties, expiring access and roles without confirmation" src="docs/images/readme/reports.png" align="right" width="46%">

**And the rest of the daily work:**

- Joiners and leavers with checklists, keys, access cards and devices
- "My team" for managers: they only see their own people and report changes themselves
- Recertification, with hints on permissions nobody has used for months
- Tickets in Jira, Zammad, ServiceNow or OTRS/Znuny, or changes applied by the agent
- An audit log protected by a hash chain and an audit report as PDF
- Several companies and areas in one installation
- Interface in English and German

All of it in detail: [docs/features.md](docs/features.md)

<br clear="right">

## Why I built Pakt

I have worked in small firms, mid-sized companies and large corporations. The same thing kept coming up: business
software is hard to see through. Prices hide behind subscription tiers, nobody can say what it will cost in the end,
and the data sits in a cloud nobody in the company actually picked.

Pakt is meant to be the opposite. A small IT team should be able to set it up and run it alone, without consultants
and without weeks of training. It runs on your own server, your data stays in the building, and it costs nothing.
Pakt was built with a lot of help from AI tools. I check, test and maintain what goes in.

## Try it on your own machine

All you need is Docker. Rust, the database and the build tools run in containers.

```sh
git clone https://github.com/Tytosoft/Pakt.git
cd Pakt
./build.sh --serve --detach     # first run takes a few minutes
./build.sh --credentials        # shows the generated passwords
```

Then open <http://127.0.0.1:8090> and sign in as `admin`. The sample data is a holding with two subsidiaries,
16 people, open requests, a running recertification and an agent that has already found a few typical problems.

<details>
<summary><b>Installing Docker, other sample accounts, starting over</b></summary>
<br>

**Docker on Linux:** Docker with the Compose plugin from your package manager, for example
`sudo apt install docker.io docker-compose-v2`, then `sudo usermod -aG docker $USER` and log in again.

**Docker on Windows:** [Docker Desktop](https://www.docker.com/products/docker-desktop/) with Linux containers and
[Git for Windows](https://git-scm.com/download/win). Run the commands in **Git Bash**.

The sample accounts show Pakt from different seats:

| Account | What it shows |
|---|---|
| `admin` | everything, including administration |
| `t.kraemer` | manager of the sales company |
| `e.kaya` | key user in sales, may request access |
| `personal` | HR, requests access for all companies |
| `pruefer` | auditor: reads everything, changes nothing |
| `m.fuchs` | IT operations, carries out tasks |
| `j.roth` | manager in purchasing, only sees "My team" |

| What you want | Command |
|---|---|
| stop Pakt | `docker rm -f pakt` |
| start again | `./build.sh --serve --detach` |
| fresh sample data (**deletes everything**) | `./build.sh --serve --reset --detach` |
| start empty with the setup wizard | `./build.sh --serve --reset --no-demo --detach` |

When you start empty, the wizard asks for a setup code: `docker exec pakt cat /data/setup-code.txt`.
The first start also creates `.local/backup-identity.txt`, the key for encrypted backups. For a test it doesn't
matter; with real data keep it somewhere safe, away from this machine.

</details>

## Install it in your company

You need a Debian or Ubuntu server with 2 CPUs, 4 GB RAM and 20 GB disk, plus a DNS name for Pakt.

```sh
curl -fLO https://github.com/Tytosoft/Pakt/releases/latest/download/pakt-installer.sh
sudo bash pakt-installer.sh
```

The installer checks the signatures, asks a few questions (company network or internet, name, HTTPS, backup key),
sets up Docker and starts Pakt with HTTPS. A wizard in the browser does the rest. Proxies and TLS inspection are
supported. Updates go through `deploy/update.sh`, which backs up the database first and rolls back on its own if the
new version doesn't come up.

Details, unattended installs, an internal CA and running it in a Linux VM on Windows Server:
[docs/operations.md](docs/operations.md#installation)

## Security

A tool that decides who gets access must not become the back door itself. What I paid most attention to:

- Sign-in with passkeys, an authenticator app or Microsoft Entra ID; admins can be limited to passkeys
- Four eyes for sensitive changes, such as making someone an administrator
- Row-level security in PostgreSQL, so a bug in the application alone does not expose someone else's data
- A tamper-evident audit log (hash chain)
- Daily encrypted backups, with the key kept off the server, and a weekly test restore
- No tracking, no calls to third parties, signed releases and images

Threat model and remaining risks: [docs/security.md](docs/security.md). Please report vulnerabilities privately, as
described in [SECURITY.md](SECURITY.md).

## Under the hood

The server is Rust with [axum](https://github.com/tokio-rs/axum), the interface is
[Leptos](https://github.com/leptos-rs/leptos) compiled to WebAssembly, and the data lives in PostgreSQL 18. Everything
runs in Linux containers on x86_64 and ARM. No Windows Server or SQL Server licence needed. If you want to build it
yourself or run the tests, start with [docs/development.md](docs/development.md).

| Topic | Where |
|---|---|
| all features | [docs/features.md](docs/features.md) |
| installation, updates, backups | [docs/operations.md](docs/operations.md) |
| agent for AD, Entra ID, file servers and Exchange | [docs/agent.md](docs/agent.md) |
| security and threat model | [docs/security.md](docs/security.md) |
| versions and support | [docs/releases.md](docs/releases.md) |
| HTTP API | [docs/api.md](docs/api.md) |
| retention and deletion (GDPR) | [docs/retention.md](docs/retention.md) |
| development and tests | [docs/development.md](docs/development.md) |

## Help and feedback

Found a bug or missing something? Open an [issue](https://github.com/Tytosoft/Pakt/issues). If Pakt saves you time
and you'd like to give something back, there is a [Ko-fi page](https://ko-fi.com/tytosoft). It's optional and
changes nothing about what you get.

## Licence

Pakt is free software under the [GNU Affero General Public License 3.0](LICENSE). You may use, change and share it.
If you offer a modified version to others, even only over a network, you have to publish its source under the same
licence. Third-party components: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
