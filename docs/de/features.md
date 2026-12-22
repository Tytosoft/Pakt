# Pakt im Detail

[English version](../features.md)

Hier steht ausführlich, was Pakt kann und wie es sich verhält. Den schnellen Überblick und die Anleitung zum
Ausprobieren gibt es in der [README](../../README.de.md), Installation und Betrieb in [operations.md](operations.md).

## Zugriffsmodell

Bereiche bilden einen Baum: **Firma → Tochterfirma → Bereich**. Konten bekommen je Bereich eine Stufe,
direkt oder über **Kontogruppen**:

| Stufe | darf |
|---|---|
| Sehen | Personen, Rechte und Anträge im Bereich sehen |
| Anfragen | zusätzlich Rechte beantragen und Entzüge anfragen |
| Verwalten | zusätzlich Rechte direkt ändern, Anträge genehmigen, Abweichungen klären |

Eine Stufe gilt für den Bereich und alles darunter; es zählt die höchste. Administratoren sehen und
verwalten alles und pflegen Konten, Gruppen, Bereiche, Zuweisungen und den Rechtekatalog unter „Verwaltung“.

Daneben gibt es **Zusatzstufen** für einzelne Aufgaben, ohne Personenseiten und Anträge zu öffnen. Sie gelten ebenfalls
nach unten und können neben einer Stufe stehen. In der Datenbank öffnet eine Zusatzstufe die Bereiche nur in den
Transaktionen der Seiten, für die sie gedacht ist.

| Zusatzstufe | darf |
|---|---|
| Nur Berichte | Berichte, CSV-Export und Prüfbericht des Bereichs |
| Nur Rezertifizieren | Rezertifizierungen im Bereich sehen und entscheiden |
| Datenschutz | Auskunft nach Art. 15 DSGVO, Stand der Löschfristen |
| Protokoll lesen | das ganze Protokoll durchsuchen und exportieren |

## Übersicht

Die Startseite ist die Übersicht aus Panels im 12er-Raster, aufgebaut wie man es von Monitoring-Werkzeugen kennt:

- **Zeitraum** (7, 30 oder 90 Tage, mit `t ←` / `t →` verschiebbar) und **Variablen** Bereich, System und Risiko
  gelten für alle Panels und stehen in der Adresse (`#uebersicht?zeitraum=7&system=ad&risiko=high`), damit
  Lesezeichen und geteilte Links dieselbe Ansicht zeigen. Aktualisieren von Hand (`d r`) oder alle 1 bzw. 5 Minuten.
- **Kennzahlen** mit Verlauf: offene Anträge, Anträge älter als drei Tage (rot über der Schwelle), offene
  IT-Aufgaben, Abweichungen, verwaiste Konten, Fortschritt der Rezertifizierung.
- **Anträge pro Tag** (gestellt und entschieden) mit Fadenkreuz und Tabelle, **Abweichungen je System**,
  **Läufe der Anbindungen** der letzten 24 Stunden als Zustands-Zeitleiste (ok, Warnung, Fehler, kein Lauf; der Agent
  gilt nach einer Stunde ohne Lieferung als still), **offene Anträge**, Zeitplan und **Ereignisse**
  (Protokoll nur für Administratoren und „Protokoll lesen“, sonst nur Warnungen der Anbindungen).
- **Panel groß** (`v` oder Augen-Symbol): Anträge mit **Inspektor** rechts (Freigabekette, Rückfragen, Entscheidung),
  `j`/`k` blättern, `Enter` öffnen, `a` genehmigen, `r` ablehnen, `c` Rückfrage, `Esc` zurück.

Die Läufe kommen aus jeder Lieferung des Agenten (je System, mit Fehlermeldungen als Warnung, fehlende Systeme als
Fehler) und aus den Durchgängen des Ticketsystems; gespeichert werden 30 Tage (Tabelle `connector_runs`, ohne
Personendaten). Die Diagramme sind Inline-SVG ohne Bibliothek und ohne `style`-Attribute.

## Rechteverwaltung

**Personen**
- Arten: Mitarbeitende, **Externe** (Pflicht-Enddatum höchstens ein Jahr, Sponsor verlängert) und **technische Konten**
  (verantwortliche Person, Zweck, E-Mail optional).
- Stammdaten mit Personalnummer, Kostenstelle, Standort, Vertragsart; **Vorgesetzte als Verknüpfung** zur Person.
- **Import aus der Personalabteilung** (CSV mit Semikolon oder Komma, Abgleich über die Personalnummer): erst Vorschau,
  dann übernehmen; Rollen folgen sofort ihren Regeln.
- Ein- und Austritte mit Datum, **Ruhen** bei Elternzeit oder langer Krankheit (Rechte bleiben gespeichert, gelten aber nicht).
- **Konto mit Person verknüpfen**: Über die eigenen Rechte entscheidet immer jemand anderes (keine Selbstfreigabe,
  keine direkten Änderungen an sich selbst, keine Rezertifizierung eigener Einträge).

**Rechte und Rollen**
- **Rechtekatalog** mit Zielsystem, Risiko, Owner, Höchstdauer; **privilegierte Rechte** nur stundenweise (1 bis 72 Stunden),
  danach entzieht der Dienst sie innerhalb von fünf Minuten.
- **Rollen** mit Regeln nach Bereich, Personenart, Abteilung, Funktion, Standort, Kostenstelle und Vertragsart
  (je Merkmal mehrere Werte, „oder“; zwischen Merkmalen „und“). Änderungen werden sofort abgeglichen und protokolliert.
- **Vorschläge für Rollen**: Rechte, die in einer Abteilung mindestens 60 % direkt haben, als Rolle anlegen oder aufnehmen.
- **Vergleich** zweier Personen; Fehlendes lässt sich gezielt gesammelt beantragen.
- Befristungen, Funktionstrennung (Konflikt nur als bestätigte Ausnahme), Herkunft jedes Rechts mit „Warum?“-Kette.

**Anträge und Freigaben**
- **Freigabekette** je Antrag: Vorgesetzte, Verwalten im Bereich, Owner, zweite Person. Standard: Verwalten im Bereich,
  Owner falls gesetzt, bei hohem Risiko eine zweite Person; je Recht oder Rolle einstellbar. Fehlt der Owner, sieht er
  den Bereich nicht oder ist er selbst betroffen, springt „Verwalten im Bereich“ ein.
- **Neuer Antrag**: für eine Person Rechte und Rollen nach Kategorien auswählen (oder als Kacheln oder Tabelle, „wie
  Teamkollege“, was im Team üblich ist, Freigabekette je Eintrag) und aus der Antragsübersicht als einen Antrag
  abschicken. Konflikte mit der Funktionstrennung klärt man vor dem Absenden: eines weglassen, ein vorhandenes im selben
  Antrag abgeben oder bewusst als Ausnahme beantragen.
- **Sammelanträge** (mehrere Rechte, eine Begründung, „Alle genehmigen“), **Rückfragen** am Antrag,
  **Ablehnen nur mit Begründung**, Zurückziehen.
- **Vertretung** für bis zu drei Monate: Die Vertretung gibt in deinem Namen frei, protokolliert mit beiden Namen.
- **Benachrichtigungen** in Pakt (Glocke) und per E-Mail; Teams-Kanal per Workflow-Webhook.
- **Fristen und Eskalation**: Erinnerung nach 3 Tagen, Eskalation an die Administratoren nach 7 Tagen (einstellbar).
  Dazu Hinweise vor Ablauf befristeter Rechte, vor dem Ende externer Zugänge und vor fälligen Rezertifizierungen.

**IT-Aufgaben**
- Jede Änderung am Soll (Antrag, Rolle, Befristung, Austritt, Rezertifizierung) wird zur **IT-Aufgabe**; erst nach
  „umgesetzt“ gilt ein Recht als wirksam, bis dahin steht „IT-Aufgabe offen“ daran. Überholte Aufgaben brechen von selbst ab.
- Je Zielsystem einstellbar: **Aufgabe in Pakt** für eine Kontogruppe (je Recht abweichend, z. B. ERP-Betreuung),
  **Ticket** in Jira, Zammad, ServiceNow oder OTRS/Znuny (Stand kommt zurück) oder **automatisch über den Agenten**.
  
- Beim Austritt zusätzlich „Konten sperren“.

**Abgleich**  (aus den Momentaufnahmen des Agenten, siehe [agent.md](agent.md))
- **Ist ohne Soll** (übernehmen, entfernen lassen, Ausnahme) und **wirksames Soll ohne Ist** (erneut umsetzen).
- **Verwaiste Konten**: Konten ohne Person, Personen ohne Konto, noch aktive Konten nach Austritt oder beim Ruhen.
- **Ungenutzte Rechte** nach Nutzung der Gruppe oder letzter Anmeldung (Schwelle einstellbar), Entzug beantragen.
- **Ordnerbaum mit Zugriffspfaden**: je Ordner wer welche Stufe hat und über welche Gruppen (Ordnergruppe →
  Abteilungsgruppe → Konto), oder umgekehrt: auf welche Ordner eine Person kommt. Nur für die oberste Firma.
- **Ordnerrechte**: Benutzer direkt in der ACL, „Jeder“ und ähnlich weite Gruppen, verwaiste SIDs, fehlende Soll-Gruppe.
- **Postfächer**: Vollzugriff, „Senden als“, „Senden im Auftrag“, gedeckt oder nicht.

**Alltag**
- **Meine Aufgaben**: alles, was auf das Konto wartet, auf einer Seite: Freigaben, Rezertifizierungen, IT-Aufgaben,
  Checklistenpunkte, in 14 Tagen endende Rechte der eigenen Leute und fällige Rückgaben; die Zahl steht in der Navigation.
- **Filter und Sortierung**: Personen nach Status, Bereich, Art und Rolle, sortiert nach Name, Bereich, Eintritt oder
  Austritt; Anträge nach Risiko, System, Zeitraum, sortiert nach Alter, Wartezeit oder Risiko.
- **Gespeicherte Ansichten** je Liste, für sich, eine eigene Kontogruppe oder alle; **Export** der angezeigten Zeilen
  als Excel oder CSV (protokolliert, Formeln entschärft).
- **Massenaktionen**: Personen auswählen (auch alle gefilterten) und eine Rolle auf einmal zuordnen oder entziehen,
  mit Begründung und Befristung; je Person dieselben Prüfungen wie einzeln, Ergebnis je Person.

**Mein Team (Führungskräfte)**
- Wer an Personen als **Führungskraft** eingetragen ist, sieht unter „Mein Team“ nur seine Mitarbeitenden und ihre Rechte.
  Ohne weitere Rechte bleibt es bei dieser einen Seite; der Server verweigert alles andere.
- **Eintritt melden** mit Fragen an die Führungskraft (Laptop, Handy, Karte …), Rechten „wie bei“ einer Kollegin und Freitext
  für Fehlendes; **Austritt melden** mit Grund und „fristlos“. Rechte beantragen oder als „nicht mehr nötig“ melden.
- **Austrittsakte** für die IT: Liste der IT, Rückgaben und alle Rechte, die entzogen werden, an einer Stelle zum Abhaken.

**Geräte und Checklisten**
- **Checklisten für Ein- und Austritt** aus Vorlagen (Verwaltung → Checklisten): je Punkt zuständige Kontogruppe,
  Bereich und Fälligkeit relativ zum Stichtag. Die Punkte entstehen von selbst, sobald ein Eintritt bevorsteht oder
  ein Austritt geplant ist, und verschwinden, wenn der Austritt aufgehoben wird.
- **Schlüssel, Zutrittskarten und Geräte**: ausgeben (mit Rückgabedatum), zurücknehmen, als verloren melden, ausmustern.
  Beim Austritt kommt je ausgegebener Sache ein Rückgabepunkt in die Checkliste; überfällige Rückgaben stehen bei den Aufgaben.
- **Kosten**: Kosten je Monat im Rechtekatalog (z. B. Lizenzen), im Bericht als Summe je Bereich und je Recht.

**Kontrolle und Nachweise**
- **Rezertifizierung** je Bereich, auch **wiederkehrend** (vierteljährlich, halbjährlich, jährlich) mit Prüfenden
  (Verwalten im Bereich, Vorgesetzte oder Owner) und Erinnerungen eine Woche und drei Tage vor der Frist.
  **Empfehlungen** aus der Nutzung im Zielsystem, gesammelt übernehmbar; „Weiß nicht“ gibt den Eintrag an die
  nächste zuständige Person weiter (höchstens dreimal).
- **Berichte** mit CSV-Export und **Prüfbericht als PDF** (Kennzahlen, Rollen, Rezertifizierungen, Funktionstrennung,
  Ausnahmen, hohe Risiken, Stand der Protokollkette, Feld für die Unterschrift).
- **Protokoll** mit Hash-Kette: durchsuchen nach Text, Aktion und Zeitraum, CSV-Export mit Hash je Eintrag.
- **Datenschutz**: Auskunft nach Art. 15 als JSON, **Löschfristen** mit Anonymisierung, siehe
  [retention.md](retention.md).

**Hilfe und Barrierefreiheit**
- **Hilfe** hinter dem „?“ oben rechts oder der Taste `?`: oben **„Auf dieser Seite“** (worum es auf der aktuellen
  Seite geht), darunter die **Begriffe** und alle Tastenkürzel; leere Seiten nennen den nächsten Schritt.
- **Tastatur**: Menüs und die Personenauswahl lassen sich mit Pfeiltasten, Pos1, Ende, Enter und Esc bedienen.
- **WCAG 2.2 AA**: geprüft mit axe-core auf allen Hauptseiten und Dialogen, dunkel und hell (`tools/a11y-check.mjs`,
  0 Verstöße); Sprung zum Inhalt, Meldungen über Live-Regionen, modale Dialoge mit Fokus und Esc, Kontraste
  in beiden Darstellungen, „weniger Bewegung“ wird beachtet.

**Updates**
- **Fertige, signierte Images** aus einer Registry (`PAKT_IMAGE`, `PAKT_VERSION`); `tools/supply-chain.sh
  --registry …` baut, scannt, schiebt und signiert sie.
- **Release-Kanäle** stabil und Vorschau mit festem Unterstützungszeitraum, Sicherheitsupdates auch für die vorige
  Reihe ([releases.md](releases.md)).
- **`deploy/update.sh <Version|stable|security|preview>`**: Signatur prüfen, sichern, Migrationen an einer Kopie der Datenbank prüfen,
  umstellen, auf die neue Version warten, bei Fehler zurück. Migrationen erweitern nur (Test), daher läuft die
  vorige Version auch mit dem neueren Schema.
- **Hinweis auf neue Versionen** über einen Update-Feed (`PAKT_UPDATE_FEED`, abschaltbar): Verwaltung → Betrieb,
  Gesundheitsprüfung und eine Benachrichtigung je Version; Sicherheitsupdates hervorgehoben.
- **Agent aktualisiert sich selbst**: nur mit gültiger Signatur (ECDSA P-256) gegen den Schlüssel in seiner
  Konfiguration; Pakt zeigt veraltete Agenten.

**Einrichtung und Anbindung**
- **Einrichtungsassistent** beim ersten Start (Firma und Administrator, Passkey, Mailserver, Microsoft), „Einrichtung
  zu … %“ auf der Übersicht, **Selbstprüfung** vor dem Go-live (Seite und `server self-check`).
- **Einstellungen im Programm**: Mailserver, Teams, Ticketsystem, Microsoft und Fristen mit „Verbindung prüfen“.
- **Struktur aus dem AD übernehmen**  (Verwaltung → Bestand übernehmen): OUs als Bereiche, Konten als Personen, Gruppen als Rechte
  samt Mitgliedschaften; erst prüfen, dann übernehmen, nichts doppelt.
- **Agent mit Einmal-Code** und signiertem Installationspaket; **Beispieldaten** in einem Schritt entfernen.
- **Erstbefüllung per Import** (Verwaltung → Import): Bereiche, Rechtekatalog und Rollen als CSV aus Excel, erst Vorschau,
  dann übernehmen; bekannte Einträge werden aktualisiert, nichts wird gelöscht. Personen über Personen → Import.
- **Programmierschnittstelle mit Token**  (Verwaltung → Anbindungen → API-Zugänge): Schlüssel `rgt_…` je Konto, nur lesend
  oder auch schreibend, befristet und widerrufbar. Ein Schlüssel handelt mit den Stufen seines Kontos; Verwaltung und das
  eigene Konto gehen nie über Schlüssel. Siehe [api.md](api.md).
- **Sprache**: Oberfläche auf Deutsch oder Englisch (Mein Konto → Darstellung, auf der Anmeldeseite unten), gilt für das
  Konto auf jedem Rechner. E-Mails, Tickets, Prüfbericht, CSV-Exporte und Protokolleinträge bleiben auf Deutsch.

### Einstellungen für Benachrichtigungen

Am einfachsten unter **Verwaltung → Einstellungen**. Als Umgebungsvariablen: in `.local/server.env` ergänzen (wird
von `build.sh` eingelesen), danach den Dienst neu starten. Im Programm Gespeichertes hat Vorrang;
`PAKT_SETTINGS_LOCKED=1` lässt nur die Variablen gelten.

```
PAKT_BASE_URL=https://pakt.example.com
PAKT_SMTP_URL=smtp://benutzer:passwort@mail.example.com:587?tls=required
PAKT_MAIL_FROM=pakt@example.com
PAKT_TEAMS_WEBHOOK=https://…            # Workflow „Post to a channel when a webhook request is received“
PAKT_REMIND_DAYS=3
PAKT_ESCALATE_DAYS=7
```

Ohne Mailserver erscheinen Benachrichtigungen nur in Pakt. E-Mail-Adressen pflegt jede Person unter „Mein Konto“,
Administratoren beim Verknüpfen von Konto und Person.

### Anmeldung mit Microsoft, Ticketsystem, Passkeys

```
# Entra ID: App-Registrierung (Web), Umleitung https://pakt.example.com/api/sso/callback
PAKT_OIDC_ISSUER=https://login.microsoftonline.com/<Mandanten-ID>/v2.0
PAKT_OIDC_CLIENT_ID=…
PAKT_OIDC_CLIENT_SECRET=…
PAKT_OIDC_TRUST_MFA=1            # optional: 2FA-Pflicht gilt immer als erfüllt (wenn bedingter Zugriff MFA erzwingt)

# Ticketsystem für IT-Aufgaben (jira, zammad, servicenow, otrs)
PAKT_TICKET_SYSTEM=jira
PAKT_TICKET_URL=https://company.atlassian.net
PAKT_TICKET_USER=pakt@example.com   # Jira/ServiceNow: Basic-Auth; leer: Bearer-Token
PAKT_TICKET_TOKEN=…
PAKT_TICKET_QUEUE=IAM                 # Jira: Projekt, Zammad: Gruppe, ServiceNow: Zuweisungsgruppe, OTRS: Queue
PAKT_TICKET_TABLE=sc_task             # nur ServiceNow
PAKT_TICKET_POLL_SECS=300

# Passkeys: Domäne aus PAKT_BASE_URL; abweichend
PAKT_WEBAUTHN_RP_ID=pakt.example.com
PAKT_WEBAUTHN_ORIGINS=https://pakt.intern.example.com
```

Ob ein Zielsystem als Aufgabe, Ticket oder über den Agenten umgesetzt wird, stellen Administratoren unter
**Verwaltung → Anbindungen** ein. Für OTRS/Znuny ist `PAKT_TICKET_URL` die Adresse des Webservice
(…/nph-genericinterface.pl/Webservice/Pakt) mit den Abläufen `POST /Ticket` und `GET /Ticket/:TicketID`.

## Bedienen

- `Strg+K`: Suche nach Personen und Seiten; `1` bis `9`: Bereiche wechseln, `0`: Verwaltung, `?`: Hilfe zur Seite und Begriffe;
  Symbol oben links: Navigation einklappen
- Übersicht: `d r`, `t ←`/`t →`, `v`, `j`/`k`, `Enter`, `a`, `r`, `c`, `Esc` (siehe oben)
- Klick auf den eigenen Namen: Mein Konto (Passwort, 2FA und Passkeys, Sitzungen, Darstellung hell/dunkel/wie System, Sprache)
- Sonne/Mond oben rechts: zwischen hell und dunkel umschalten; die Wahl gilt für das Konto auf jedem Rechner

## Sicherheit im Detail

- **Passwörter** mit Argon2id (OWASP-Parameter), Anmeldeversuche gebremst (5 je Konto, 25 je Adresse in 15 Minuten),
  gleiche Antwortzeit bei unbekannten Namen.
- **Zwei-Faktor-Anmeldung** nach RFC 6238 (Authenticator-App), jeder Code gilt nur einmal,
  10 Wiederherstellungscodes (nur als HMAC gespeichert). Das TOTP-Geheimnis liegt verschlüsselt
  (XChaCha20-Poly1305, an das Konto gebunden) in der Datenbank.
- **Pflicht-2FA** für alle Mitglieder von Kontogruppen mit „2FA Pflicht“. Alle anderen, auch Administratoren,
  richten sie freiwillig unter „Mein Konto“ ein (für Administratoren dort empfohlen).
  Kommt jemand während einer laufenden Sitzung in eine solche Gruppe, muss er beim nächsten Klick einrichten.
- **Passkeys** (WebAuthn, ES256 und RS256): Windows Hello, Fingerabdruck oder Sicherheitsschlüssel als zweiter
  Faktor statt des Codes oder ganz ohne Passwort (dann mit PIN oder Biometrie am Gerät). Geprüft werden Herkunft,
  Domäne, Challenge (einmalig, fünf Minuten), Signatur und Zähler; gespeichert wird nur der öffentliche Schlüssel.
- **Anmeldung mit Microsoft** (Entra ID, OpenID Connect mit PKCE): ID-Token mit RS256 gegen die Schlüssel des
  Mandanten geprüft (Aussteller, Empfänger, Ablauf, Nonce), der Ablauf an den Browser gebunden. Konten werden über
  die Objekt-ID verknüpft, beim ersten Mal über die E-Mail. „Nur Microsoft“ schaltet das eigene Passwort ab.
  Die 2FA-Pflicht gilt als erfüllt, wenn Entra MFA bestätigt (`amr`), sonst fragt Pakt den eigenen Faktor ab.
- **Austritt sperrt**: Mit dem Austritt einer Person werden ihre Konten in Pakt gesperrt und ihre Sitzungen beendet.
- **Sitzungen**: zufälliges 256-Bit-Token, in der Datenbank nur als Hash, Cookie `HttpOnly` und `SameSite=Strict`
  (mit HTTPS zusätzlich `Secure` und `__Host-`), 30 Minuten Leerlauf, höchstens 10 Stunden, neues Token nach der Anmeldung.
  Unter „Mein Konto“ stehen alle eigenen Sitzungen mit Gerät, Adresse und Anmeldeweg; einzeln oder überall beenden.
- **Erster Start** nur mit Einrichtungscode vom Server; **Geheimnisse der Einstellungen** verschlüsselt und nie in einer Antwort.
- **Agent**: Anmeldung mit Einmal-Code, eigener Schlüssel je Agent (nur als Hash gespeichert, jederzeit neu), liest oder darf zusätzlich umsetzen.
  Pakt verbindet sich nie ins Firmennetz.
- **CSRF-Schutz** über einen Wert je Sitzung im Kopf `X-CSRF-Token`, dazu Herkunftsprüfung.
- **Strikte Content Security Policy** ohne `unsafe-inline`: erlaubt ist genau das Startskript über seinen Hash.
  Keine `style=`-Attribute, kein `innerHTML` (auch der QR-Code wird als SVG-Pfad gezeichnet).
- **Rechte je Bereich** werden bei jeder Anfrage im Server geprüft. Unsichtbare Personen liefern 404, nicht 403.
- **Row-Level Security** in PostgreSQL als zweite Schicht: Der Dienst arbeitet mit der Rolle `bt_app`, die weder
  Tabellen besitzt noch RLS umgehen darf; jede Transaktion nennt zuerst das Konto. Migrationen und Wartung laufen
  getrennt als `bt_owner`. Personen lassen sich nicht löschen, das Protokoll nur lesen und anhängen.
- **Vier-Augen-Prinzip**: Eigene Anträge entscheidet immer jemand anderes. In der Verwaltung gelten neue
  Administratoren, entzogene Administratorrollen, das Abschalten der 2FA- oder Passkey-Pflicht, geänderte
  Löschfristen und die Anmeldung mit Microsoft erst, wenn ein zweiter Administrator bestätigt (Verwaltung → Bestätigungen, verfällt nach 7 Tagen).
- **Nur Passkey** je Kontogruppe: phishing-resistente Anmeldung, Codes aus der App und Wiederherstellungscodes
  gelten dann nicht, die MFA von Entra ersetzt den Passkey nicht.
- **Erneute Bestätigung** vor kritischen Schritten (Administratorrolle, Zwei-Faktor zurücksetzen, Einmalpasswort,
  API- und Agentenschlüssel, Löschfristen, Netze, Bestätigungen): nach `PAKT_REAUTH_SECS` (Standard 10 Minuten)
  fragt ein Dialog nach Passkey, Code oder, nur ohne zweiten Faktor, Passwort und führt den Schritt dann aus.
- **Netze**: API-Schlüssel, Agenten und die Verwaltung lassen sich auf Adressbereiche beschränken; Schutz gegen
  Selbstaussperrung, Notausgang `server admin-networks --clear`.
- **Protokoll** nur anhängend mit Hash-Kette; die Verwaltung zeigt, ob die Kette intakt ist. Weitergabe an ein
  SIEM  (Syslog nach RFC 5424 über TLS, TCP oder UDP, Webhook als JSON oder Splunk HEC) und täglicher Anker
  der Kette außerhalb (SIEM, Mail); „Mit Anker prüfen“ deckt auch Änderungen mit Datenbankzugriff auf.
- **Lieferkette**: cargo-deny (RustSec, Lizenzen, Herkunft), Stücklisten (CycloneDX), Trivy-Scan des Images,
  signierte Releases (cosign), `/.well-known/security.txt`. Bedrohungsmodell in [security.md](security.md).
- Schlüssel getrennt je Zweck, abgeleitet aus `secret.key` (wird beim ersten Start angelegt, nur für den Dienst lesbar).
- Schriften lokal, keine Anfragen an fremde Server.

## Betrieb

- **Datensicherung**: Der Container `pakt-backup` (Image aus `tools/Dockerfile.backup`) sichert die
  Datenbank täglich (`pg_dump`, geprüft mit `pg_restore --list`), spielt wöchentlich eine Sicherung probeweise in eine
  Prüfdatenbank ein und verschlüsselt sie dann mit age, ebenso den Hauptschlüssel. Der private Schlüssel zum
  Entschlüsseln liegt nicht auf dem Server: `tools/backup-key.sh` erzeugt das Paar (`build.sh` beim ersten Start
  von selbst), danach `.local/backup-identity.txt` an einen sicheren Ort bringen. Aufbewahrung 14 Tage, auf Wunsch
  eine Kopie an ein zweites Ziel (`BACKUP_COPY_DIR`, `BACKUP_RCLONE_REMOTE`). Wiederherstellen:
  `tools/restore.sh` (listet), `tools/restore.sh --file <Datei>.dump.age --key <privater Schlüssel> --yes`.
- **Gesundheitsprüfung** (Verwaltung → Betrieb): Datenbank, Wartung, Ablauf privilegierter Rechte, Datensicherung,
  Wiederherstellungstest, Agenten und Ticketsystem . Für das Monitoring `GET /health` (Gesamtstand, 503 bei Fehler) und mit
  `Authorization: Bearer <PAKT_HEALTH_TOKEN>` alle Prüfungen. Schlägt etwas fehl, bekommen Administratoren einmal am Tag
  eine Benachrichtigung.
- **Echtbetrieb** auf einem Linux- oder Windows-Server mit Docker, x86_64 oder ARM (arm64): `deploy/` (Compose mit Datenbank, Pakt, Datensicherung und Caddy
  für HTTPS mit Let's Encrypt oder eigenem Zertifikat). Schritt für Schritt in [operations.md](operations.md).
- **Installation** mit dem Installer `pakt-installer.sh` aus dem GitHub-Release oder aus dem Installationspaket
  (`pakt-deploy-<Version>.zip` und `pakt-<Version>-<amd64|arm64>.tar`): `deploy/server-setup.sh --archive …` richtet
  einen frischen Debian- oder Ubuntu-Server ein (Updates, Firewall, Docker, Pakt mit Zertifikat); Updates mit `deploy/update.sh file …`,
  Sicherheitsupdates auf Wunsch automatisch. Die laufende Version und verfügbare Updates stehen unten links in der
  Navigation.
- **Frei und Open Source** (AGPL-3.0): ohne Grenze bei der Zahl der Personen, alle Funktionen sind enthalten.
- **Bildschirm**: Pakt ist für Computer ausgelegt (ab 1024 Pixel Breite), nicht für Handys.

