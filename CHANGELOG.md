# Version history

Newest version first. Pakt shows the section of the installed version under Administration → Operations, and
`tools/supply-chain.sh` builds the update feed (`update.json`) from this file. Headings carry "security update",
"preview" and "supported until YYYY-MM-DD" in brackets (support periods: [docs/releases.md](docs/releases.md)).
German: [CHANGELOG.de.md](CHANGELOG.de.md).

## 1.0.1 – 2026-12-22 (supported until 2031-12-15)

This one is mostly about daily use. Requesting and approving access was more awkward than it needed to be, and some
pages fell apart in smaller windows.

- Every request now has its own review page with the effects, any conflicts and the approval chain. Requests with high
  risk or a segregation-of-duties conflict can only be decided there, no longer with a quick click in a list.
- "Back to the list" really takes you back: filters, sorting and scroll position are still there. In "My tasks" the
  person you were working on stays unfolded.
- "Request access" is now called "New request" and sorted by category. If you preferred the tiles or the table, you
  will find both under "View".
- You can search for the person by name, personnel number or area. Your entries stay when you look something up on
  another page in between.
- Before you submit, a summary shows what you are requesting, what it costs per month and year, and whether the rights
  get in each other's way.
- IT tasks are grouped by person. Task, target account and status have their own columns.
- After the first setup, the big card on the overview shrinks to a thin bar. It still names what is missing, such as
  two-factor sign-in, a second administrator or HTTPS.
- Accounts, the rights catalogue and reconciliation no longer overlap in narrow windows. The smallest supported width is
  still 1024 pixels.
- Text is larger and has more contrast, menus can be used with the arrow keys, and a status always has a symbol or a word
  next to its colour.
- Fixed: the overview refreshed itself in the background and kept idle sessions alive. They now end on time.
- Fixed: signing out could fail without telling you. Pakt now says so and lets you try again.
- Fixed: a request could contain something other than the selection that had just been checked for conflicts.
- Fixed: some pages kept loading forever when the server did not answer. They now show an error and a "Try again" button.
- Fixed: on slow computers the cursor could jump back while you were typing your password, and the rest of it ended up
  readable in the user name field.
- For developers: the build and test scripts also work with Podman. Servers still run on Docker, nothing changes there.

## 1.0.0 – 2026-12-15 (supported until 2031-12-15)

First public release of Pakt as open source under the GNU Affero General Public License 3.0.

- **Request and approve access**: catalogue with a cart, approval chains (manager, owner, IT, any number of steps),
  four-eyes principle; nobody decides on their own request.
- **Fulfilment**: approved rights become tasks for IT, tickets in Jira, Zammad, ServiceNow or OTRS/Znuny, or are
  applied by the agent; a right only counts as in effect once it has been carried out.
- **Reconciliation**: the agent reads Active Directory, Entra ID, file servers and Exchange Online and shows access
  without a request, orphaned accounts and long-unused rights.
- **My team**: managers see only their own people, report joiners and leavers and get a checklist for every exit.
- **Joiners and leavers**: checklists, keys, access cards, devices, Microsoft 365 licences and costs per area;
  a standard package per role and area.
- **Recertification**: regular reviews by the people responsible, with suggestions for rights nobody uses.
- **Evidence**: tamper-evident audit log (hash chain), audit report as PDF, SIEM export, GDPR retention and deletion.
- **Sign-in and security**: passkeys, authenticator app, Microsoft Entra ID (OIDC), passkey-only for groups,
  row-level security in PostgreSQL, signed releases, encrypted daily backups with a weekly restore test.
- **Operation**: installer for Debian and Ubuntu with progress display (English, German with `--lang de`), works
  behind a proxy and with TLS inspection; `deploy/update.sh` backs up, checks migrations on a copy and rolls back on
  its own if something goes wrong.
- **Interface** in English and German, several companies and areas in one installation.
