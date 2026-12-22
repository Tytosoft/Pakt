# Programming interface

[Deutsche Version](de/api.md)

Other systems (HR software, service desk, scripts) read and write Pakt through the same JSON API that the interface uses.
They sign in with an API key.

## API keys

Administrators create keys under **Administration → Connectors**:

- A key belongs to an **account** and acts with its levels (view, request, manage per area) and additional levels. The same
  row-level security as in the browser filters the data. Ideally create one account per system, e.g. `svc-hr`, with only the
  areas it needs.
- **Scope**: read only (`GET` only) or read and write.
  Keys of **administrator accounts** are always read only (creating or using a writing key is refused); use a separate account with the needed levels for writing integrations.
- **Validity**: 1 to 730 days or unlimited. Revoking takes effect immediately.
- The key (`rgt_…`) is shown **once**. Pakt only stores its hash.
- Never through keys: administration (`/api/admin/…`), your own account (`/api/me/…`, passkeys), saved views and export
  (`/api/views`, `/api/export`) and notifications. This also applies to keys of administrator accounts.
- Creating, revoking and all changes through the API are in the audit log (with the account's name).

```sh
curl -s -H "Authorization: Bearer rgt_…" https://pakt.example.com/api/persons
```

Changing calls with a key need no CSRF token (that protects browser sessions only):

```sh
curl -s -X POST -H "Authorization: Bearer rgt_…" -H "Content-Type: application/json" \
  -d '{"person_id": 12, "catalog_id": 4, "change": "grant", "reason": "Trade fair project"}' \
  https://pakt.example.com/api/requests
```

## Responses and errors

- Success: `200` with JSON, `201` on creation, `204` without content.
- Errors: JSON `{"code": "…", "message": "…"}`; the message is in German.
  `401` key invalid or expired, `403` not allowed (also: key is read only), `404` missing or not visible (Pakt deliberately
  does not distinguish), `409` conflict (e.g. the person already has the permission), `422` invalid input.
- Dates in requests as `YYYY-MM-DD`, in responses mostly `DD.MM.YYYY` for display.

## Important endpoints

Response types are in `crates/model/src/dto.rs`, `browse.rs` and `setup.rs` (same names as below).

### People

| Method and path | Purpose |
|---|---|
| `GET /api/persons` | visible people (`PersonSummary`) |
| `GET /api/persons/{id}` | person with permissions, roles, history, accounts (`PersonDetail`) |
| `POST /api/persons` | create a person (`PersonInput`), roles follow their rules |
| `PATCH /api/persons/{id}` | change master data |
| `POST /api/persons/{id}/exit` | plan an exit (`{"date": "2027-03-31", "reason": "…"}`) or exit immediately (empty date) |
| `POST /api/persons/import` | sync with HR (CSV, `apply: false` first for a preview) |
| `GET /api/persons/{id}/assets` | issued keys, cards, devices |
| `GET /api/persons/{id}/checklist` | joiner and leaver checklist items |

### Permissions, roles, requests

| Method and path | Purpose |
|---|---|
| `GET /api/catalog` | permission catalogue with risk, owner, cost and type (`kind`: `license`, `group`, `mailbox`, `folder`, `app`, `remote`, `other`) |
| `GET /api/roles` | roles with content, rule and members |
| `GET /api/admin/standard` | standard package (Microsoft licenses, portals, remote access, equipment questions, checklist items) with `present` per entry (`StandardPackage`); administrators only, not via API key |
| `POST /api/admin/standard` | take over the chosen entries (`StandardApply` with `keys`, `device_group_id`, `checklist_group_id` → `StandardResult` with `created`, `skipped`); existing entries are skipped; administrators only |
| `POST /api/persons/{id}/grants` | grant a permission directly (with *Manage*) |
| `POST /api/persons/{id}/roles` | assign a role (`RoleAssign`) |
| `POST /api/persons/bulk/roles` | give or revoke a role for several people (`BulkRoles`) |
| `GET /api/requests` | requests (`RequestView` with approval chain) |
| `POST /api/requests` | submit a request (`NewRequest`) |
| `POST /api/requests/batch` | submit several items as one (`NewBatch`); `give_up` gives up permissions in the same request, `strict` rejects open conflicts with 409 |
| `POST /api/requests/{id}/decision` | approve or reject (`Decision`) |
| `GET /api/shop/{person_id}` | "New request" page for a person: state, approval chain, how many in the team have it (`ShopPage`) |
| `POST /api/shop/check` | segregation-of-duties conflicts of a selection (`CartInput` → `CartCheck`) |
| `POST /api/reviews/{id}/advice` | apply recommendations of a recertification (`ReviewBulk`) |
| `POST /api/reviews/{id}/items/{item}/forward` | pass an entry on ("Not sure") |

### IT tasks, reconciliation, overview

| Method and path | Purpose |
|---|---|
| `GET /api/tasks` | IT tasks |
| `POST /api/tasks/{id}` | report as done or failed (`TaskAction`) |
| `GET /api/drifts` | deviations between target and actual |
| `GET /api/sync/folders` | folder tree, with `?person=` only one person's folders (top company or administrator) |
| `GET /api/sync/folder?path=` | who reaches a folder and through which groups (`FolderDetail`) |
| `GET /api/dashboard?days=30` | key figures and daily values |
| `GET /api/my/work` | everything waiting for the account (`MyWork`) |
| `GET /api/reports` | reports including cost per area (`ReportData`) |
| `GET /api/reports/grants.csv` | all permissions as CSV |
| `GET /api/audit` | search the audit log (with "Read audit log") |

### Devices and checklists

| Method and path | Purpose |
|---|---|
| `GET /api/assets` | keys, cards, devices with current holder |
| `POST /api/assets/{id}/issue` | issue (`AssetIssueInput`) |
| `POST /api/assets/{id}/return` | take back or report as lost (`AssetReturnInput`) |
| `GET /api/checklists` | open checklist items |
| `POST /api/checklists/{id}` | tick off (`ChecklistAction`) |
| `GET /api/persons/{id}/offboarding` | leaver file (`OffboardingView`): admins, fulfillers, View in the area |
| `POST /api/persons/{id}/offboarding/now` | carry out leaving now (admins, fulfillers, Manage) |

### My team (managers)

Applies to people whose manager is the person linked to the account. Accounts with no other rights ("managers only",
`Me.team_only`) may call only these paths and their own account; everything else: 403.

| Method and path | Purpose |
|---|---|
| `GET /api/team` | own team with status (`TeamPage`) |
| `GET /api/team/form` | questions, catalogue and colleagues for the joiner form (`TeamForm`) |
| `POST /api/team/persons` | report joiner (`NewTeamPerson`) |
| `GET /api/team/persons/{id}` | person with access (with type), open requests and equipment (`TeamPersonView`, `equipment`: issued, provided, requested) |
| `POST /api/team/persons/{id}/requests` | request access (`TeamRightsInput`) |
| `POST /api/team/persons/{id}/revoke` | "No longer needed": removal request (`TeamRevokeInput`) |
| `POST /api/team/persons/{id}/role-hint` | "Role no longer fits" to the area administrators (`TeamRoleHintInput`) |
| `POST /api/team/persons/{id}/exit` | report leaver (`TeamExitInput`) |
| `POST /api/team/persons/{id}/exit/cancel` | withdraw a reported leaving date |

## Health check

`GET /health` needs no API key, optionally the value of `PAKT_HEALTH_TOKEN` (see [operations.md](operations.md#monitoring)).

## Agents

The agent uses its own keys (`rga_…`) and its own endpoints under `/api/agent/…`, see [agent.md](agent.md).

| Endpoint | Purpose |
|---|---|
| `POST /api/agent/enroll` | exchange a one-time code for the agent's key |
| `POST /api/agent/snapshot` | snapshot of the target systems |
| `GET /api/agent/tasks`, `POST /api/agent/tasks/{id}` | fetch approved changes and report the result |
| `GET /api/agent/update` | latest agent version with SHA-256 and signature (validly signed packages only) |
| `GET /api/agent/update/script` | the signed script |

Agent keys can be restricted to networks under Administration → Connectors.
