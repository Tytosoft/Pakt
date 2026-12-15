# Sicherheit von Pakt

[English version](../security.md)

Pakt verwaltet, wer worauf zugreifen darf. Wer Pakt übernimmt, kann sich selbst Rechte geben oder
Spuren verwischen. Deshalb gilt: jede Stufe so knapp wie möglich, kritische Schritte doppelt abgesichert,
und was trotzdem passiert, bleibt nachweisbar. Dieses Dokument beschreibt Bedrohungen, Schutzmaßnahmen und
was Administratoren beim Betrieb beachten. Sicherheitslücken in Pakt selbst bitte vertraulich über
GitHub melden, siehe [SECURITY.md](../../SECURITY.md). `/.well-known/security.txt` einer Installation (Variable
`PAKT_SECURITY_CONTACT`) nennt den Kontakt des jeweiligen Betreibers.

## Was geschützt wird

| Wert | Warum er wichtig ist |
|---|---|
| Soll-Rechte, Rollen, Freigaben | Wer sie ändert, ändert Zugriffe in AD, Entra ID, Dateiservern und Exchange (über den Agenten) |
| Protokoll | Nachweis für Audits (ISO 27001, NIS2) und Aufklärung; muss vollständig und unverändert bleiben |
| Anmeldedaten | Passwort-Hashes, Zwei-Faktor-Geheimnisse (verschlüsselt mit dem Hauptschlüssel), Passkeys, Sitzungen |
| Schlüssel | Hauptschlüssel `secret.key`, API- und Agentenschlüssel (nur als Hash gespeichert), privater Schlüssel der Datensicherung |
| Personendaten | Stammdaten, Begründungen, Auskunft nach Art. 15 DSGVO; Löschfristen nach [retention.md](retention.md) |

## Wer angreift

1. **Von außen über das Netz**: Passwörter raten, Sitzungen stehlen, Phishing nach Codes, Lücken in
   Abhängigkeiten.
2. **Angemeldete Nutzer mit zu viel Neugier**: fremde Bereiche lesen, eigene Rechte erweitern.
3. **Ein Administrator, dessen Konto übernommen wurde oder der selbst böswillig handelt**.
4. **Wer den Server oder die Datenbank erreicht** (Betriebssystem, Sicherungen, Datenbankzugang).
5. **Die Lieferkette**: manipulierte Abhängigkeiten oder Images.

## Schutzmaßnahmen

### Anmeldung
- Passwörter mit Argon2id, gebremste Fehlversuche (je Konto und je Adresse), gleiche Antwortzeit bei
  unbekannten Namen. Jeder Versuch zählt, bevor das Passwort oder der Code geprüft wird; so kommen auch viele
  gleichzeitige Anfragen nicht an der Grenze vorbei. Argon2 läuft höchstens so oft gleichzeitig, wie der
  Server Kerne hat (gegen Erschöpfen von Speicher und Threads).
- Zweiter Faktor per Authenticator-App oder Passkey; je Kontogruppe als Pflicht. **Nur Passkey** lässt
  ausschließlich Passkeys zu (phishing-resistent nach BSI und NIS2): Codes aus der App und
  Wiederherstellungscodes gelten dann nicht, die MFA von Entra ID ersetzt den Passkey nicht.
- Sitzungen: Token nur als Hash gespeichert, Cookie `HttpOnly`, `SameSite=Strict`, unter HTTPS `Secure`
  und `__Host-`; 30 Minuten Ruhe oder 10 Stunden höchstens, CSRF-Wert für jede ändernde Anfrage.

### Kritische Schritte
- **Erneute Bestätigung**: Administrator machen oder entziehen, Zwei-Faktor zurücksetzen, Einmalpasswort,
  API- und Agentenschlüssel anlegen, Agenten ändern, Gruppenmitglieder, Bereichsrechte und Zusatzstufen,
  Löschfristen, Netze der Verwaltung, Bestätigen nach dem Vier-Augen-Prinzip. Dazu im eigenen Konto: Passkey
  einrichten oder entfernen, Authenticator-App einrichten, neue E-Mail-Adresse, Verknüpfen mit Microsoft. So
  richtet sich niemand mit einem gestohlenen Sitzungscookie einen eigenen, dauerhaften Anmeldeweg ein. Gilt die letzte Anmeldung oder Bestätigung länger als `PAKT_REAUTH_SECS` (Standard 600 s),
  fragt Pakt erneut nach Passkey, Code oder (nur ohne zweiten Faktor) Passwort.
- **Vier Augen in der Verwaltung**: neue Administratoren, entzogene Administratorrollen, das Abschalten der
  2FA- oder Passkey-Pflicht und geänderte Löschfristen gelten erst, wenn ein zweiter Administrator bestätigt.
  Wer beantragt hat oder selbst betroffen ist, bestätigt nicht. Mit nur einem Administrator gilt die Änderung
  sofort (protokolliert), damit sich kleine Installationen nicht blockieren.
  Ebenso das **Entfernen eines Mitglieds** aus einer Gruppe mit 2FA- oder Passkey-Pflicht; solche Gruppen mit
  Mitgliedern lassen sich nicht löschen.
  Das gilt auch für ein **neu angelegtes Administratorkonto** (bis zur Bestätigung ein normales Konto) und für
  die Anmeldung mit Microsoft in den Einstellungen.
- **Erster Start**: Den ersten Administrator legt nur an, wer den Einrichtungscode kennt (Log oder Datei im
  Datenordner). Der Code gilt einmal, Versuche sind gebremst; danach ist der Assistent geschlossen.
- **Einstellungen im Programm**: Geheimnisse verschlüsselt, nie in einer Antwort; ein geändertes Ziel verlangt
  das Geheimnis neu. `PAKT_SETTINGS_LOCKED=1` nimmt die Pflege ganz aus dem Programm.
- **Netze**: API-Schlüssel, Agenten und die Verwaltung lassen sich auf Netze beschränken. Gegen
  Selbstaussperrung prüft Pakt die eigene Adresse; Notausgang auf dem Server:
  `server admin-networks --clear`.

### Anmeldung mit Microsoft
- Autorisierungscode mit PKCE, `state` an den Browser gebunden, Nonce; ID-Token nur RS256, Aussteller,
  Empfänger und Ablauf geprüft.
- Verknüpfen über die E-Mail-Adresse (nur wenn eingeschaltet) gilt nicht für Gastkonten, nicht für Adressen,
  deren Domain der Mandant nicht verifiziert hat (Claim `xms_edov`, in Entra als optionaler Claim im ID-Token
  einschalten), und nie für Administratoren: Der Claim `email` ist bei Entra nicht bestätigt („nOAuth“).
  Administratoren verknüpfen bewusst unter Mein Konto → Sicherheit.

### Agenten
- Ein System gehört dem Agenten, der es zuerst geliefert hat; ein anderer übernimmt erst, wenn ein Administrator
  den bisherigen deaktiviert oder löscht. Ergebnisse von Aufgaben nimmt Pakt nur vom zuständigen Agenten an.

### Daten und Rechte
- Zwei Datenbankrollen: `bt_owner` (Schema) und `bt_app` (nur Daten). Row-Level Security in PostgreSQL
  begrenzt jede Abfrage auf die Bereiche des Kontos, auch bei Fehlern in einer Route.
- Niemand entscheidet über eigene Anträge oder ändert die eigenen Rechte direkt. Das gilt auch für den Umweg über die
  eigene Person: Funktion, Bereich, Austritt, Ruhen, Führungskraft (nur „Anfragen“) und Rückgabelisten ändert immer jemand
  anderes, auch beim CSV-Import. Sonst ließe sich über eine Rolle mit Regel ein Recht ohne Freigabe beschaffen.
- Rollen mit Regel nehmen keine Rechte mit hohem Risiko und keine privilegierten Rechte auf; Rollen mit hohem Risiko behalten
  in der Freigabekette die zweite Person.
- Schlüssel von Administratorkonten sind nur lesend. Ein Konto mit Startpasswort kommt erst nach dem Ändern des Passworts an
  Daten (ausgenommen Anmeldung mit Microsoft und Beispieldaten).
- Entscheidungen über einen Antrag sperren ihn (`FOR UPDATE`), damit zwei gleichzeitige Entscheidungen keine Stufe überspringen.
- Strenge Content-Security-Policy (keine Inline-Skripte außer dem gehashten Start, keine `style`-Attribute),
  `X-Frame-Options: DENY`, Prüfung der Herkunft bei ändernden Anfragen.
- Benachrichtigungen in Teams und Tickets in Jira zeigen Text von Nutzern (Begründungen, Namen) nie als Link.
- `/health` nennt ohne Monitoring-Schlüssel nur den Gesamtstand, keine Version.
- Netze der Verwaltung: Von außerhalb zählt ein Administrator wie ein normales Konto, im Dienst und in der
  Row-Level Security. Ein gestohlenes Admin-Cookie öffnet dort weder die Verwaltung noch alle Bereiche.
- Caddy weist langsame Kopfzeilen (15 s) und Anfragen über 80 MB ab.

### Nachweis
- Protokoll als Hash-Kette: jeder Eintrag enthält den Hash des vorigen; die Betriebsrolle darf nur anhängen.
- Weitergabe an ein SIEM (Syslog über TLS oder Webhook) und täglicher **Anker** außerhalb von Pakt
  (SIEM, Mail). **Mit Anker prüfen** zeigt, ob die Kette noch zu einem früheren Anker passt; so fällt auch
  eine Änderung durch jemanden mit Datenbankzugriff auf, der alle Hashes neu berechnet.

### Datensicherung
- Täglich, mit age verschlüsselt für einen öffentlichen Schlüssel. Der private Schlüssel liegt beim
  Administrator, nicht auf dem Server; der Hauptschlüssel liegt nur verschlüsselt im Sicherungsordner.
- Kopie an ein zweites Ziel (Ordner oder rclone), wöchentlicher Wiederherstellungstest.

## Lieferkette

`tools/supply-chain.sh` prüft vor jedem Release:

1. **cargo-deny** (`deny.toml`): bekannte Lücken aus der RustSec-Datenbank, zurückgezogene Versionen,
   Lizenzen, nur crates.io als Quelle. Ausnahmen stehen mit Begründung und Prüfdatum in `deny.toml`.
2. **Stücklisten (SBOM)** im CycloneDX-Format für die Crates (`cargo cyclonedx`) und das Image (Trivy).
3. **Trivy** scannt das Image für den Echtbetrieb; behebbare Lücken mit Schweregrad HIGH oder CRITICAL
   brechen das Release ab. Das Image spielt beim Bauen die Sicherheitsupdates des Basis-Images ein und
   läuft als eigener Nutzer ohne Root-Rechte.
4. **Signatur**: Prüfsummen (`SHA256SUMS`) und alle Dateien werden mit cosign signiert; mit `--registry`
   kommen die Images in die Registry und werden dort signiert. `deploy/update.sh` prüft diese Signatur vor
   jedem Update.
5. **Agent**: `tools/agent-sign.sh` signiert Agent und Installationsskript mit einem eigenen Schlüssel; Agenten
   übernehmen neue Versionen nur mit gültiger Signatur, das Installationspaket prüft sie vor dem Kopieren. Neue
   Agenten melden sich mit einem Einmal-Code an, ihr Schlüssel verlässt den Rechner nie (siehe [agent.md](agent.md)).
   Wer den Pakt-Server übernommen hat, könnte allerdings das ganze Paket samt Schlüsseldatei tauschen: beim
   ersten Installieren `update-key.txt` mit dem Schlüssel aus dem Release vergleichen.

Updates verlieren nie den Rückweg: Migrationen erweitern nur, die vorige Version läuft mit dem
neueren Schema weiter (Test `migrations_only_expand`).

Release prüfen (im Ordner des Releases):

```sh
cosign verify-blob --key cosign.pub --insecure-ignore-tlog=true --signature SHA256SUMS.sig SHA256SUMS
sha256sum -c SHA256SUMS
docker load -i pakt-<Version>-amd64.tar     # auf ARM-Servern: pakt-<Version>-arm64.tar
```

Das Archiv enthält das Image als `pakt:<Version>` (so erwartet es `deploy/compose.yaml` mit `PAKT_VERSION=<Version>`)
und als `pakt:<Version>-<Architektur>`.

Images aus der Registry sind eine Liste für x86_64 und ARM; cosign hat die Liste und jedes Image darin
signiert, `cosign verify` mit Name und Version prüft also auf beiden Architekturen.

Der öffentliche Schlüssel `cosign.pub` gehört auf einem zweiten Weg zum Empfänger (z. B. im Repository), nicht nur neben das Release.

## Bekannte Restrisiken

| Risiko | Einordnung |
|---|---|
| Ein Administrator mit Zugriff auf Server und Datenbank | kann Daten ändern; der externe Anker und das SIEM machen das sichtbar, verhindern es aber nicht |
| Nur ein Administrator | das Vier-Augen-Prinzip greift erst ab zwei aktiven Administratoren |
| Verlust des privaten Sicherungsschlüssels | Sicherungen sind dann nicht mehr lesbar; Schlüssel an zwei Orten verwahren |
| Konten ohne zweiten Faktor | erneute Bestätigung nur mit Passwort; für Administratoren „Nur Passkey“ setzen |
| Agent im Firmennetz | handelt mit den Rechten seines Dienstkontos; Schlüssel auf das Netz des Agenten beschränken, „nur lesen“ wenn möglich |
| Verknüpfen über die E-Mail-Adresse | ohne `xms_edov` im Token vertraut Pakt Mitgliedern des Mandanten; den optionalen Claim einschalten oder die Verknüpfung über die Adresse aus lassen |
| PostgreSQL ohne aktuelle Sicherheitsupdates | Tags ohne Nebenversion; `deploy/update.sh` (oder `base`) zieht neu, die Selbstprüfung meldet Rückstand. Die Betriebsrolle darf keine (auch keine temporären) Objekte anlegen; das begrenzt Lücken wie CVE-2026-6460 |
| OTRS/Znuny als Ticketsystem | Pakt meldet sich je Abfrage-Durchlauf per `POST /Session` an; in der Adresse steht danach nur die kurzlebige Sitzungskennung (so verlangt es die Schnittstelle). Ein eigenes Konto nur für Pakt anlegen |
| RUSTSEC-2023-0071, RUSTSEC-2026-0387 | betreffen geheime Schlüssel in `rsa` bzw. `crypto-bigint`; Pakt prüft damit nur Signaturen mit öffentlichen Werten (siehe `deny.toml`) |

## Empfehlungen für den Betrieb

- Mindestens zwei Administratoren, beide in einer Kontogruppe mit **Nur Passkey**.
- Verwaltung auf Firmennetz oder VPN beschränken, API-Schlüssel und Agenten auf ihre Netze.
- SIEM anbinden und `PAKT_ANCHOR_MAIL` an ein Postfach außerhalb der IT-Administration setzen
  (z. B. Informationssicherheit oder Revision).
- Privaten Sicherungsschlüssel an zwei Orten verwahren, zweites Sicherungsziel einrichten, die Wiederherstellung
  einmal im Jahr komplett üben.
- Releases nur nach `cosign verify-blob` einspielen.
