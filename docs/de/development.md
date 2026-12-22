# Pakt entwickeln und testen

[English version](../development.md)

Für alle, die am Quelltext arbeiten. Zum bloßen Ausprobieren reicht die Anleitung in der [README](../../README.de.md).

## Aufbau

```
crates/model    gemeinsame Typen und die Zugriffsregeln (läuft im Server und im Browser)
crates/server   Dienst: Axum, PostgreSQL, Anmeldung, 2FA, Rechteprüfung, API, liefert die Oberfläche aus
crates/ui       Oberfläche: Leptos, kompiliert zu WebAssembly, Design „Pakt“; i18n/en.tsv: englische Texte
tools/          Build-Umgebung (Docker), Rollen für PostgreSQL, Testinstanz, API- und Klicktest,
                Datensicherung (backup.sh, backup-key.sh, restore.sh), Prüfung der Übersetzung (i18n-check.py),
                Lieferkette (supply-chain.sh: cargo-deny, SBOM, Trivy, cosign), Signatur des Agenten
                (agent-sign.sh), Barrierefreiheit (a11y-check.mjs mit axe-core), Überlappungen und abgeschnittene
                Texte bei mehreren Fensterbreiten (layout-check.mjs), alle Prüfungen (check.sh).
                Alle Skripte sind bash und laufen unter Linux sowie unter Windows in Git Bash oder WSL
tools/agent/    Agent für AD, Entra ID, Dateiserver und Exchange (PowerShell, läuft im Firmennetz)
deploy/         Echtbetrieb: Dockerfile, Compose mit Datenbank, Pakt, Datensicherung und Caddy (HTTPS),
                update.sh (sicheres Update mit Rückweg)
CHANGELOG.md    Änderungen je Version (englisch); Quelle für die Anzeige in Pakt und den Update-Feed
                (deutsche Übersetzung: CHANGELOG.de.md)
docs/           Funktionen, Sicherheit (Bedrohungsmodell), Betrieb, Versionen, API, Löschkonzept, Anleitung für
                den Agenten (englisch); deutsch in docs/de/
```

## Bauen und starten

Gebaut und betrieben wird im Linux-Container; auf dem Rechner braucht es nur **Docker** (oder **Podman**) und **bash**:

- **Linux:** Docker Engine mit Compose-Plugin (z. B. `sudo pacman -S docker docker-compose` oder
  `sudo apt install docker.io docker-compose-v2`), den eigenen Benutzer in die Gruppe `docker` aufnehmen.
- **Windows:** Docker Desktop (Linux-Container) und [Git für Windows](https://git-scm.com/download/win); die Befehle
  in **Git Bash** ausführen (oder in WSL). So stört auch Smart App Control nicht, das selbst kompilierte Programme
  wie `trunk.exe` blockiert.
- **Podman statt Docker (Linux):** läuft ohne Root-Rechte und ohne die Gruppe `docker`. Die Skripte nehmen Docker, wenn
  der eigene Benutzer es verwenden darf, sonst Podman; `PAKT_ENGINE=podman` oder das Wort `podman` in `.local/engine`
  legt es fest. In den Befehlen unten steht dann `podman` statt `docker`. Volumes teilen sich die beiden nicht. Damit
  mit `--detach` gestartete Container nach einem Neustart wiederkommen: `systemctl --user enable podman-restart.service`
  und `loginctl enable-linger`. Release-Images (`tools/supply-chain.sh` ohne `--quick`) und `tools/installer-e2e.sh`
  brauchen Docker. Im Echtbetrieb läuft Pakt mit Docker ([operations.md](operations.md)).

Rust, trunk und Node.js werden auf dem Rechner nicht gebraucht.

```sh
./build.sh --serve            # baut alles, startet unter http://127.0.0.1:8090 mit Beispieldaten
./build.sh --serve --reset    # dasselbe mit frischer Datenbank (löscht alle lokalen Daten)
./build.sh --serve --reset --no-demo   # frische Datenbank ohne Beispieldaten, mit Einrichtungsassistent
./build.sh --serve --detach   # im Hintergrund (Stoppen: docker rm -f pakt)
./build.sh --credentials           # zeigt die beim ersten Start erzeugten Zugänge
tools/dev-admin.sh            # nur lokal: Konto admin mit Passwort admin (nach --reset erneut ausführen)
```

Wer lieber direkt auf dem Rechner baut (schneller beim Entwickeln, z. B. unter Linux): Rust über `rustup`
(Toolchain aus `rust-toolchain.toml`, mit Ziel `wasm32-unknown-unknown`) und `trunk` installieren, dann
`cargo test -p model -p server` und in `crates/ui` `trunk build --release`.

`dev-admin.sh` schreibt den Hash direkt in die Datenbank und umgeht damit die Mindestlänge von 12 Zeichen,
ohne Eintrag im Protokoll. Nur für die lokale Instanz, die ausschließlich unter 127.0.0.1 lauscht.

Datenbank und Schlüssel liegen im Volume `pakt-data`.

### Beispieldaten

Holding mit den Tochterfirmen „Beispiel Vertrieb GmbH“ und „Beispiel Logistik GmbH“, 16 Personen (darunter ein externer
Dienstleister und ein technisches Konto), 8 Rollen mit Regeln, zwei Regeln zur Funktionstrennung, einem privilegierten
Recht, offenen Anträgen (einer mit Konflikt, einer mit Rückfrage), einer laufenden Rezertifizierung und einem halbjährlichen
Zeitplan. Ein Beispiel-Agent hat eine Momentaufnahme aus AD, Entra ID, Dateiserver und Exchange geliefert, mit typischen
Abweichungen (Adminrecht ohne Antrag, fehlende Gruppe, Konto einer ehemaligen Mitarbeiterin, „Jeder“ auf einer Freigabe,
verwaiste SID). Die Rechte der beiden neuen Kolleginnen und Kollegen warten noch auf ihre IT-Aufgaben.
Dazu Kosten an einigen Lizenzen, sieben Checklisten-Vorlagen (Laptop, Zutrittskarte, Einarbeitung, Unterweisung;
Abschlussgespräch, Postfach, Rückgabe der Geräte), drei Fragen an die Führungskraft für „Mein Team“ (Laptop, Diensthandy,
Zutrittskarte) und ausgegebene Schlüssel, Karten und ein Diensthandy, eine Rückgabe
schon überfällig.
Konten (t.kraemer, p.lang, c.graf, e.kaya, m.fuchs und j.roth sind mit ihren Personen verknüpft):

| Konto | Kontogruppe | Stufe | 2FA |
|---|---|---|---|
| admin | – (Administrator) | alles | freiwillig |
| t.kraemer | Führungskräfte | Verwalten: Vertriebs-GmbH | Pflicht |
| p.lang | Führungskräfte | Verwalten: Vertriebs-GmbH | Pflicht |
| c.graf | Führungskräfte | Verwalten: Buchhaltung | Pflicht |
| e.kaya | Keyuser Vertrieb GmbH | Anfragen: Vertriebs-GmbH | Pflicht |
| personal | Personalabteilung | Anfragen: alle Firmen | Pflicht |
| pruefer | Prüfer | Sehen: alle Firmen, Protokoll lesen | freiwillig |
| m.fuchs | IT-Betrieb, ERP-Betreuung | keine Bereiche, setzt Aufgaben um | Pflicht |
| datenschutz | – | Datenschutz und Protokoll lesen: alle Firmen | freiwillig |
| j.roth | – | keine; Führungskraft im Einkauf, sieht nur „Mein Team“ | freiwillig |

Die Passwörter werden beim ersten Start zufällig erzeugt (`./build.sh --credentials`).

## Prüfen

Alle Prüfungen laufen in Containern gegen eine eigene Testinstanz; die normale Instanz (Port 8090) bleibt unberührt.
Für API-Test und Übersetzung braucht es zusätzlich Python 3 (Linux: `python3`, Windows: `py`).

```sh
# Unit-Tests (TOTP-Prüfvektoren, Verschlüsselung, Passwörter, Stufen im Baum, Datumsprüfung, CSV)
tools/check.sh unit

# API-Test (mit SIEM-Ersatz für Syslog und Webhook, Update-Feed und Selbstaktualisierung des Agenten) gegen
# eine eigene Testinstanz auf Port 8091 mit Mailpit, Jira-Ersatz und OpenID-Connect-Testserver; startet auch den Agenten im
# Simulationsmodus und eine leere Instanz (Port 8092) für den Assistenten. Die Läufe des Agenten selbst
# (Windows-Werkzeug) prüft der Test nur unter Windows; unter Linux werden diese Prüfungen übersprungen.
tools/check.sh api

# Klicktest (Screenshots, Passkey über den virtuellen Authenticator, englische Oberfläche) im
# Playwright-Container, im Netzwerk des Pakt-Containers (localhost, sicherer Kontext für Passkeys)
tools/check.sh ui

# Barrierefreiheit (WCAG 2.2 A/AA, axe-core), dunkel und hell
tools/check.sh a11y

# Darstellung (Deutsch und Englisch): Überlappungen, abgeschnittene Texte, verschobene Tabellenköpfe, 1024 bis 1920 px
tools/check.sh layout

# Übersetzung: meldet Texte ohne englischen Eintrag in crates/ui/i18n/en.tsv
tools/check.sh i18n

tools/check.sh all          # alles nacheinander
tools/test-stack.sh            # nur die Testinstanz aufsetzen (http://127.0.0.1:8091)
tools/test-stack.sh --remove   # Testinstanz entfernen

# Lieferkette: --quick prüft nur Abhängigkeiten und erzeugt die SBOM; ohne --quick zusätzlich Image,
# Trivy-Scan, Prüfsummen und cosign-Signatur nach release/<Version>/
tools/supply-chain.sh --quick
```

