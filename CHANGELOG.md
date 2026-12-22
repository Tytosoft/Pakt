# Version history

Newest version first. Pakt shows the section of the installed version under Administration → Operations, and
`tools/supply-chain.sh` builds the update feed (`update.json`) from this file. Headings carry "security update",
"preview" and "supported until YYYY-MM-DD" in brackets (support periods: [docs/releases.md](docs/releases.md)).
German: [CHANGELOG.de.md](CHANGELOG.de.md).

## Unreleased

- **Review page per request**: impact, conflicts and approval chain in one place. Requests with high risk or a
  segregation-of-duties conflict can only be decided there.
- **Requests**: number, person and area come first, a conflict takes the full width. "Back to the list" restores filters,
  sorting and position, and the review page names who is still missing after your own approval.
- **Menu**: headings for the groups; "Tasks" is now "My tasks", "Request access" is now "New request".
- **New request**: permissions and roles are grouped into categories that unfold; tiles and table remain under "View".
  "Go to request" opens the request summary with the form in a side window, and faults appear right at the field.
  The person is found by name, personnel number or area, person and "Go to request" stay in view while scrolling, and
  the input survives a change of page.
- **Request summary**: it shows scope, cost per month and year, the shortest duration and the state of the
  conflict check. Contents of roles count, and rights without a recorded price are named.
- **Catalogue**: tiles show title, status, risk and price; approval chain, owner and contents unfold under "Details".
- **Overview**: figures that need action are wider and larger. Arrangements you have customised stay as they are.
- **IT tasks**: the person stands once above their tasks, below it named columns for task, target account and status.
  The line below the title counts what is listed at the moment.
- **Setup**: once the first setup is over, the overview keeps a slim bar that names open security measures.
- **Operation**: all menus work with the arrow keys, the counters in the navigation always stay visible, and after a
  review the same person is still unfolded under "My tasks".
- **Narrow windows**: accounts, rights catalogue, deviations and the bar at the top adapt to the space; nothing overlaps
  or is cut off in the middle of a word any more.
- **Readability**: larger type, higher contrast, visible field borders; status is never shown by colour alone.
- **Loading errors**: pages that cannot load their data say so and offer "Try again" instead of loading forever.
- **Fixed**: automatic refreshing no longer extends the session, a failed sign-out is reported and can be repeated, the
  request only contains the selection that was checked, which now survives a loading error, and the overview shows
  loading errors.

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
