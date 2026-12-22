# Programmierschnittstelle

[English version](../api.md)

Andere Systeme (Personalsoftware, Service-Desk, Skripte) lesen und schreiben Pakt über dieselbe
JSON-API, die auch die Oberfläche nutzt. Sie melden sich mit einem API-Schlüssel an.

## API-Schlüssel

Administratoren legen Schlüssel unter **Verwaltung → Anbindungen → API-Zugänge** an:

- Ein Schlüssel gehört zu einem **Konto** und handelt mit dessen Stufen (Sehen, Anfragen, Verwalten je
  Bereich) und Zusatzstufen. Dieselbe Row-Level Security wie im Browser filtert die Daten. Am besten
  ein eigenes Konto je System anlegen, z. B. `svc-personio`, und ihm nur die nötigen Bereiche geben.
- **Umfang**: „nur lesen“ (nur `GET`) oder „lesen und schreiben“.
  Schlüssel von **Administratorkonten** sind immer „nur lesen“ (Anlegen und Nutzung eines schreibenden Schlüssels werden abgelehnt); für schreibende Anbindungen gibt es ein eigenes Konto mit den nötigen Stufen.
- **Gültigkeit**: 1 bis 730 Tage oder unbegrenzt. Widerrufen wirkt sofort.
- Der Schlüssel (`rgt_…`) wird **einmal** angezeigt. Pakt speichert nur seinen Hash.
- Nie über Schlüssel: Verwaltung (`/api/admin/…`), das eigene Konto (`/api/me/…`, Passkeys), gespeicherte
  Ansichten und Export (`/api/views`, `/api/export`) und Benachrichtigungen. Diese Grenze gilt auch für Schlüssel von Administratorkonten.
- Anlegen, Widerrufen und alle Änderungen über die API stehen im Protokoll (mit dem Namen des Kontos).

Aufruf:

```sh
curl -s -H "Authorization: Bearer rgt_…" https://pakt.example.com/api/persons
```

Ändernde Aufrufe mit Schlüssel brauchen kein CSRF-Token (das schützt nur Browser-Sitzungen):

```sh
curl -s -X POST -H "Authorization: Bearer rgt_…" -H "Content-Type: application/json" \
  -d '{"person_id": 12, "catalog_id": 4, "change": "grant", "reason": "Projekt Messe"}' \
  https://pakt.example.com/api/requests
```

## Antworten und Fehler

- Erfolg: `200` mit JSON, `201` beim Anlegen, `204` ohne Inhalt.
- Fehler: JSON `{"code": "…", "message": "…"}` mit sprechender Meldung auf Deutsch.
  `401` Schlüssel ungültig/abgelaufen, `403` nicht erlaubt (auch: Schlüssel nur lesend), `404` nicht da
  oder nicht sichtbar (Pakt unterscheidet das bewusst nicht), `409` Konflikt (z. B. hat die Person das
  Recht schon), `422` Eingabe fehlerhaft.
- Datumsangaben in Anfragen als `JJJJ-MM-TT`, in Antworten meist als `TT.MM.JJJJ` zur Anzeige.

## Wichtige Endpunkte

Die Typen der Antworten stehen in `crates/model/src/dto.rs`, `browse.rs` und `setup.rs` (gleiche Namen wie unten).

### Personen

| Methode und Pfad | Zweck |
|---|---|
| `GET /api/persons` | sichtbare Personen (`PersonSummary`) |
| `GET /api/persons/{id}` | Person mit Rechten, Rollen, Verlauf, Konten (`PersonDetail`) |
| `POST /api/persons` | Person anlegen (`PersonInput`), Rollen folgen ihren Regeln |
| `PATCH /api/persons/{id}` | Stammdaten ändern |
| `POST /api/persons/{id}/exit` | Austritt planen (`{"date": "2027-03-31", "reason": "…"}`) oder sofort (leeres Datum) |
| `POST /api/persons/import` | Abgleich mit der Personalabteilung (CSV, erst `apply: false` zur Vorschau) |
| `GET /api/persons/{id}/assets` | ausgegebene Schlüssel, Karten, Geräte |
| `GET /api/persons/{id}/checklist` | Punkte der Ein- und Austrittscheckliste |

### Rechte, Rollen, Anträge

| Methode und Pfad | Zweck |
|---|---|
| `GET /api/catalog` | Rechtekatalog mit Risiko, Owner, Kosten und Art (`kind`: `license`, `group`, `mailbox`, `folder`, `app`, `remote`, `other`) |
| `GET /api/roles` | Rollen mit Inhalt, Regel und Mitgliedern |
| `GET /api/admin/standard` | Standardpaket (Microsoft-Lizenzen, Portale, Fernzugriff, Ausstattungsfragen, Checklistenpunkte) mit `present` je Eintrag (`StandardPackage`); nur Administratoren, nicht per API-Schlüssel |
| `POST /api/admin/standard` | gewählte Einträge übernehmen (`StandardApply` mit `keys`, `device_group_id`, `checklist_group_id` → `StandardResult` mit `created`, `skipped`); Vorhandenes wird übersprungen; nur Administratoren |
| `POST /api/persons/{id}/grants` | Recht direkt erteilen (mit „Verwalten“) |
| `POST /api/persons/{id}/roles` | Rolle zuordnen (`RoleAssign`) |
| `POST /api/persons/bulk/roles` | mehreren Personen eine Rolle geben oder entziehen (`BulkRoles`) |
| `GET /api/requests` | Anträge (`RequestView` mit Freigabekette) |
| `POST /api/requests` | Antrag stellen (`NewRequest`) |
| `GET /api/shop/{person_id}` | Seite „Neuer Antrag“ für eine Person: Stand, Freigabekette, wie viele im Team es haben (`ShopPage`) |
| `POST /api/shop/check` | Konflikte eines Warenkorbs mit der Funktionstrennung (`CartInput` → `CartCheck`) |
| `POST /api/requests/batch` | Sammelantrag (`NewBatch`); `give_up` gibt Rechte im selben Antrag ab, `strict` weist offene Konflikte mit 409 ab |
| `GET /api/sync/folders` | Ordnerbaum, mit `?person=` nur Ordner einer Person (oberste Firma oder Administrator) |
| `GET /api/sync/folder?path=` | Wer auf einen Ordner zugreift und über welche Gruppen (`FolderDetail`) |
| `POST /api/reviews/{id}/advice` | Empfehlungen einer Rezertifizierung übernehmen (`ReviewBulk`) |
| `POST /api/reviews/{id}/items/{item}/forward` | Eintrag weitergeben („Weiß nicht“) |
| `POST /api/requests/{id}/decision` | genehmigen oder ablehnen (`Decision`) |

### IT-Aufgaben, Abgleich, Übersicht

| Methode und Pfad | Zweck |
|---|---|
| `GET /api/tasks` | IT-Aufgaben |
| `POST /api/tasks/{id}` | als umgesetzt oder fehlgeschlagen melden (`TaskAction`) |
| `GET /api/drifts` | Abweichungen Soll/Ist |
| `GET /api/dashboard?days=30` | Kennzahlen und Tageswerte der Übersicht |
| `GET /api/my/work` | alles, was auf das Konto wartet (`MyWork`) |
| `GET /api/reports` | Berichte inkl. Kosten je Bereich (`ReportData`) |
| `GET /api/reports/grants.csv` | alle Rechte als CSV |
| `GET /api/audit` | Protokoll durchsuchen (mit „Protokoll lesen“) |

### Geräte und Checklisten

| Methode und Pfad | Zweck |
|---|---|
| `GET /api/assets` | Schlüssel, Karten, Geräte mit aktueller Ausgabe |
| `POST /api/assets/{id}/issue` | ausgeben (`AssetIssueInput`) |
| `POST /api/assets/{id}/return` | zurücknehmen oder als verloren melden (`AssetReturnInput`) |
| `GET /api/checklists` | offene Checklistenpunkte |
| `POST /api/checklists/{id}` | abhaken (`ChecklistAction`) |
| `GET /api/persons/{id}/offboarding` | Austrittsakte (`OffboardingView`): Admin, Umsetzende, Sehen im Bereich |
| `POST /api/persons/{id}/offboarding/now` | Austritt sofort umsetzen (Admin, Umsetzende, Verwalten) |

### Mein Team (Führungskräfte)

Gilt für Personen, bei denen die mit dem Konto verknüpfte Person als Führungskraft eingetragen ist. Konten ohne andere
Rechte („reine Führungskraft“, `Me.team_only`) dürfen nur diese Pfade und das eigene Konto aufrufen; alles andere: 403.

| Methode und Pfad | Zweck |
|---|---|
| `GET /api/team` | eigene Mitarbeitende mit Stand (`TeamPage`) |
| `GET /api/team/form` | Fragen, Katalog und Kollegen für das Eintrittsformular (`TeamForm`) |
| `POST /api/team/persons` | Eintritt melden (`NewTeamPerson`) |
| `GET /api/team/persons/{id}` | Person mit Rechten (mit Art), offenen Anträgen und Ausstattung (`TeamPersonView`, `equipment`: ausgegeben, bereitgestellt, beantragt) |
| `POST /api/team/persons/{id}/requests` | Rechte beantragen (`TeamRightsInput`) |
| `POST /api/team/persons/{id}/revoke` | „Nicht mehr nötig“: Entzugsantrag (`TeamRevokeInput`) |
| `POST /api/team/persons/{id}/role-hint` | „Rolle passt nicht mehr“ an die Verwaltenden (`TeamRoleHintInput`) |
| `POST /api/team/persons/{id}/exit` | Austritt melden (`TeamExitInput`) |
| `POST /api/team/persons/{id}/exit/cancel` | gemeldeten Austritt zurücknehmen |

## Gesundheitsprüfung

`GET /health` braucht keinen API-Schlüssel, sondern optional den Wert aus `PAKT_HEALTH_TOKEN`
(siehe [operations.md](operations.md#überwachung)).

## Agenten

Der Agent für AD, Entra ID, Dateiserver und Exchange nutzt eigene Schlüssel (`rga_…`) und eigene
Endpunkte unter `/api/agent/…`, siehe [agent.md](agent.md).

| Endpunkt | Zweck |
|---|---|
| `POST /api/agent/enroll` | Einmal-Code gegen den Schlüssel des Agenten tauschen |
| `POST /api/agent/snapshot` | Momentaufnahme der Zielsysteme |
| `GET /api/agent/tasks`, `POST /api/agent/tasks/{id}` | genehmigte Änderungen abholen und Ergebnis melden |
| `GET /api/agent/update` | neueste Version des Agenten mit SHA-256 und Signatur (nur gültig signierte Pakete) |
| `GET /api/agent/update/script` | das signierte Skript |

Agenten-Schlüssel lassen sich unter Verwaltung → Anbindungen auf Netze beschränken.
