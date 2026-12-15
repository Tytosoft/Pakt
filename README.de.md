<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/banner-dark.png">
  <img alt="Pakt: wer in Ihrer Firma was darf, und warum" src="docs/images/readme/banner-light.png">
</picture>

<p align="center">
  <a href="https://github.com/Tytosoft/Pakt/releases/latest"><img alt="Aktuelle Version" src="https://img.shields.io/github/v/release/Tytosoft/Pakt?style=flat-square&color=6a55f0&label=release"></a>
  <a href="LICENSE"><img alt="Lizenz: AGPL-3.0" src="https://img.shields.io/badge/licence-AGPL--3.0-6a55f0?style=flat-square"></a>
  <a href="https://github.com/Tytosoft/Pakt/actions/workflows/checks.yml"><img alt="Prüfungen" src="https://img.shields.io/github/actions/workflow/status/Tytosoft/Pakt/checks.yml?style=flat-square&label=checks"></a>
  <img alt="Rust" src="https://img.shields.io/badge/Rust-axum%20%2B%20Leptos-555?style=flat-square&logo=rust">
  <img alt="PostgreSQL 18" src="https://img.shields.io/badge/PostgreSQL-18-555?style=flat-square&logo=postgresql&logoColor=white">
  <img alt="x86_64 und ARM" src="https://img.shields.io/badge/runs%20on-x86__64%20%7C%20ARM-555?style=flat-square">
</p>

<p align="center">
  <a href="#ausprobieren"><b>Ausprobieren</b></a> ·
  <a href="#in-der-firma-installieren"><b>Installieren</b></a> ·
  <a href="docs/de/features.md"><b>Funktionen</b></a> ·
  <a href="docs/de/operations.md"><b>Betrieb</b></a> ·
  <a href="CHANGELOG.de.md"><b>Änderungen</b></a> ·
  <a href="README.md"><b>English</b></a>
</p>

<br>

In fast jeder Firma wird irgendwann eine Frage unangenehm: **Wer darf hier eigentlich was, und warum?** Wer kommt an
das Finanzlaufwerk, wer liest das Vertriebspostfach mit, wer hat noch ein Konto, obwohl er im Frühjahr gegangen ist?
In den meisten kleinen und mittleren Firmen steht das in Excel-Listen, alten E-Mails und in den Köpfen von zwei, drei
Leuten.

Pakt bringt das an eine Stelle. Mitarbeitende beantragen Rechte, die Richtigen genehmigen sie, die IT richtet sie ein,
und ein Agent prüft, ob Active Directory, Entra ID, die Dateiserver und Exchange wirklich so aussehen, wie Pakt es
sagt. Auch ein Jahr später lässt sich noch zeigen, wer was genehmigt hat.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/readme/overview-dark.png">
  <img alt="Die Übersicht in Pakt mit offenen Entscheidungen, Kennzahlen und Abweichungen je System" src="docs/images/readme/overview-light.png">
</picture>

<sub>Die Bilder zeigen die englische Oberfläche mit den (deutschen) Beispieldaten.</sub>

## Was Pakt kann

<table>
  <tr>
    <td width="50%" valign="top">
      <img alt="Rechte beantragen mit Warenkorb" src="docs/images/readme/catalogue.png">
      <h3>Rechte bestellen wie im Shop</h3>
      Ordner, Gruppen, Lizenzen oder ganze Rollen aus dem Katalog in den Warenkorb legen und mit Begründung
      abschicken. Pakt zeigt vorher, wer genehmigen muss, und meldet Konflikte bei der Funktionstrennung, bevor der
      Antrag rausgeht.
    </td>
    <td width="50%" valign="top">
      <img alt="Offene Anträge mit ihrer Genehmigungskette" src="docs/images/readme/requests.png">
      <h3>Genehmigen in einer klaren Kette</h3>
      Bereich, Owner, bei heiklen Rechten eine zweite Person. Alle bekommen eine E-Mail oder eine Teams-Nachricht,
      und über eigene Anträge entscheidet immer jemand anderes. Wirksam ist ein Recht erst, wenn die IT es
      eingerichtet hat.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <img alt="Abgleich mit Active Directory, Entra ID, Dateiserver und Exchange Online" src="docs/images/readme/sync.png">
      <h3>Sehen, was wirklich eingestellt ist</h3>
      Ein kleiner Agent im Firmennetz liest AD, Entra ID, Dateifreigaben und Exchange Online. Rechte ohne Antrag,
      verwaiste Konten und „Jeder“ auf einer Freigabe erscheinen als Abweichungen, die man abarbeiten kann.
    </td>
    <td width="50%" valign="top">
      <img alt="Eine Person mit Rechten nach Art und dem Grund für jedes Recht" src="docs/images/readme/person.png">
      <h3>Wissen, warum jemand etwas hat</h3>
      Jedes Recht einer Person zeigt seine Herkunft: Rolle, direkte Genehmigung oder befristete Ausnahme. Ein Klick
      darauf, und Pakt sagt, wer es vergeben hat.
    </td>
  </tr>
</table>

<img alt="Berichte mit Funktionstrennung, ablaufenden Rechten und Rollen ohne Bestätigung" src="docs/images/readme/reports.png" align="right" width="46%">

**Und der Rest der täglichen Arbeit:**

- Ein- und Austritte mit Checklisten, Schlüsseln, Zutrittskarten und Geräten
- „Mein Team“ für Führungskräfte: nur die eigenen Leute, Änderungen melden sie selbst
- Rezertifizierung, mit Hinweisen auf Rechte, die seit Monaten niemand genutzt hat
- Tickets in Jira, Zammad, ServiceNow oder OTRS/Znuny, oder Umsetzung durch den Agenten
- Ein Protokoll mit Hash-Kette und ein Prüfbericht als PDF
- Mehrere Firmen und Bereiche in einer Installation
- Oberfläche auf Deutsch und Englisch

Alles im Einzelnen: [docs/de/features.md](docs/de/features.md)

<br clear="right">

## Warum es Pakt gibt

Ich habe in kleinen Firmen, im Mittelstand und in Konzernen gearbeitet. Dabei ist mir immer wieder dasselbe
aufgefallen: Software für Firmen ist undurchsichtig. Die Preise verstecken sich hinter Abostufen, kaum jemand kann
sagen, was es am Ende kostet, und die Daten liegen in einer Cloud, die sich in der Firma niemand ausgesucht hat.

Pakt soll das Gegenteil sein. Eine kleine IT soll es allein einführen und betreiben können, ohne Beraterteam und ohne
wochenlange Schulung. Es läuft auf dem eigenen Server, die Daten bleiben im Haus, und es kostet nichts. Entstanden ist
Pakt mit viel Hilfe von KI-Werkzeugen. Was hineinkommt, prüfe, teste und pflege ich selbst.

## Ausprobieren

Sie brauchen nur Docker. Rust, die Datenbank und die Build-Werkzeuge laufen in Containern.

```sh
git clone https://github.com/Tytosoft/Pakt.git
cd Pakt
./build.sh --serve --detach     # der erste Start dauert ein paar Minuten
./build.sh --credentials        # zeigt die erzeugten Passwörter
```

Danach <http://127.0.0.1:8090> öffnen und als `admin` anmelden. Die Sprache stellen Sie unten auf der
Anmeldeseite oder unter **Mein Konto → Darstellung** um. In den Beispieldaten stecken eine Holding mit zwei
Tochterfirmen, 16 Personen, offene Anträge, eine laufende Rezertifizierung und ein Agent, der schon ein paar typische
Probleme gefunden hat.

<details>
<summary><b>Docker installieren, weitere Beispielkonten, neu anfangen</b></summary>
<br>

**Docker unter Linux:** Docker mit dem Compose-Plugin aus der Paketverwaltung, etwa
`sudo apt install docker.io docker-compose-v2`, dann `sudo usermod -aG docker $USER` und einmal neu anmelden.

**Docker unter Windows:** [Docker Desktop](https://www.docker.com/products/docker-desktop/) mit Linux-Containern und
[Git für Windows](https://git-scm.com/download/win). Die Befehle in der **Git Bash** eingeben.

Die Beispielkonten zeigen Pakt aus verschiedenen Blickwinkeln:

| Konto | Was es zeigt |
|---|---|
| `admin` | alles, auch die Verwaltung |
| `t.kraemer` | Führungskraft der Vertriebsfirma |
| `e.kaya` | Key-User im Vertrieb, darf Rechte beantragen |
| `personal` | Personalabteilung, beantragt für alle Firmen |
| `pruefer` | Prüfer: liest alles, ändert nichts |
| `m.fuchs` | IT-Betrieb, setzt Aufgaben um |
| `j.roth` | Führungskraft im Einkauf, sieht nur „Mein Team“ |

| Was Sie wollen | Befehl |
|---|---|
| Pakt anhalten | `docker rm -f pakt` |
| wieder starten | `./build.sh --serve --detach` |
| frische Beispieldaten (**löscht alles**) | `./build.sh --serve --reset --detach` |
| leer starten, mit Einrichtungsassistent | `./build.sh --serve --reset --no-demo --detach` |

Beim leeren Start fragt der Assistent nach einem Einrichtungscode: `docker exec pakt cat /data/setup-code.txt`.
Der erste Start legt außerdem `.local/backup-identity.txt` an, den Schlüssel für die verschlüsselten Sicherungen. Für
einen Test ist er egal; bei echten Daten gehört er an einen sicheren Ort, weg von diesem Rechner.

</details>

## In der Firma installieren

Sie brauchen einen Debian- oder Ubuntu-Server mit 2 CPUs, 4 GB RAM und 20 GB Platte und einen DNS-Namen für Pakt.

```sh
curl -fLO https://github.com/Tytosoft/Pakt/releases/latest/download/pakt-installer.sh
sudo bash pakt-installer.sh --lang de
```

Der Installer prüft die Signaturen, stellt ein paar Fragen (Firmennetz oder Internet, Name, HTTPS, Schlüssel für die
Sicherung), richtet Docker ein und startet Pakt mit HTTPS. Den Rest erledigt ein Assistent im Browser. Proxy und
TLS-Inspektion werden unterstützt. Updates laufen über `deploy/update.sh`: Es sichert vorher die Datenbank und kehrt
von selbst zur alten Version zurück, wenn die neue nicht startet.

Einzelheiten, unbeaufsichtigte Installation, interne CA und Betrieb in einer Linux-VM auf Windows Server:
[docs/de/operations.md](docs/de/operations.md#installation)

## Sicherheit

Ein Werkzeug, das über Zugriffe entscheidet, darf selbst keine Hintertür werden. Darauf habe ich besonders geachtet:

- Anmeldung mit Passkey, Authenticator-App oder Microsoft Entra ID; Admins lassen sich auf Passkeys beschränken
- Vier Augen bei heiklen Änderungen, etwa wenn jemand Administrator werden soll
- Row-Level-Security in PostgreSQL: Ein Fehler in der Anwendung allein legt keine fremden Daten offen
- Ein Protokoll, dessen nachträgliche Änderung auffällt (Hash-Kette)
- Tägliche verschlüsselte Sicherungen, der Schlüssel liegt nicht auf dem Server, und jede Woche eine Probe-Wiederherstellung
- Kein Tracking, keine Aufrufe zu Dritten, signierte Releases und Images

Bedrohungsmodell und verbleibende Risiken: [docs/de/security.md](docs/de/security.md). Sicherheitslücken bitte
vertraulich melden, wie in [SECURITY.md](SECURITY.md) beschrieben.

## Technik

Der Server ist in Rust mit [axum](https://github.com/tokio-rs/axum) geschrieben, die Oberfläche in
[Leptos](https://github.com/leptos-rs/leptos) (WebAssembly), die Daten liegen in PostgreSQL 18. Alles läuft in
Linux-Containern, auf x86_64 und ARM. Eine Lizenz für Windows Server oder SQL Server ist nicht nötig. Wer selbst bauen
oder die Tests laufen lassen will, fängt mit [docs/de/development.md](docs/de/development.md) an.

| Thema | Wo |
|---|---|
| alle Funktionen | [docs/de/features.md](docs/de/features.md) |
| Installation, Updates, Sicherungen | [docs/de/operations.md](docs/de/operations.md) |
| Agent für AD, Entra ID, Dateiserver und Exchange | [docs/de/agent.md](docs/de/agent.md) |
| Sicherheit und Bedrohungsmodell | [docs/de/security.md](docs/de/security.md) |
| Versionen und Unterstützung | [docs/de/releases.md](docs/de/releases.md) |
| HTTP-Schnittstelle | [docs/de/api.md](docs/de/api.md) |
| Aufbewahrung und Löschung (DSGVO) | [docs/de/retention.md](docs/de/retention.md) |
| Entwicklung und Tests | [docs/de/development.md](docs/de/development.md) |

## Hilfe und Rückmeldung

Fehler gefunden oder fehlt etwas? Legen Sie gern ein [Issue](https://github.com/Tytosoft/Pakt/issues) an. Wenn Pakt
Ihnen Arbeit spart und Sie etwas zurückgeben möchten, gibt es eine [Ko-fi-Seite](https://ko-fi.com/tytosoft). Das ist
freiwillig und ändert nichts daran, was Sie bekommen.

## Lizenz

Pakt ist freie Software unter der [GNU Affero General Public License 3.0](LICENSE). Sie dürfen es nutzen, ändern und
weitergeben. Wer eine geänderte Fassung anderen anbietet, auch nur über ein Netzwerk, muss deren Quelltext unter
derselben Lizenz offenlegen. Lizenzen der Fremdkomponenten: [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).
