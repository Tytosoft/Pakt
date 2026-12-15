# Pakt im Echtbetrieb

[English version](../operations.md)

Diese Anleitung richtet Pakt auf einem eigenen Server ein: PostgreSQL, der Dienst, die tägliche
Datensicherung und Caddy als Reverse Proxy mit HTTPS, alles mit Docker Compose. Für die Entwicklung
auf dem eigenen Rechner bleibt `build.sh` zuständig (siehe [development.md](development.md)).

## Was läuft

| Container | Aufgabe | Daten |
|---|---|---|
| `db` | PostgreSQL 18 mit zwei Rollen: `bt_owner` (Schema, Migrationen) und `bt_app` (nur Daten, unter Row-Level Security) | Volume `pg` |
| `pakt` | Dienst und Oberfläche auf Port 8080 im internen Netz | Volume `data`: Hauptschlüssel `secret.key`, beim ersten Start der Einrichtungscode |
| `backup` | tägliche, mit age verschlüsselte Sicherung mit Wiederherstellungstest und Kopie an ein zweites Ziel (`tools/backup.sh`, Image aus `tools/Dockerfile.backup`) | Volume `backups` |
| `caddy` | HTTPS auf Port 443, leitet an Pakt weiter, holt Zertifikate selbst | Volumes `caddy-data`, `caddy-config` |

Von außen erreichbar sind nur Port 80 und 443 von Caddy. Die Datenbank und Pakt selbst hängen nur im
internen Docker-Netz.

## Voraussetzungen

| | |
|---|---|
| Server | Debian 12/13 oder Ubuntu 22.04/24.04, x86_64 oder ARM (arm64), 2 CPU, 4 GB RAM, 20 GB Platte. Auf Windows Server eine Linux-VM. |
| Name | Ein DNS-Name für Pakt (keine IP-Adresse), z. B. `pakt.example.com`. Im Internet holt Caddy das Zertifikat bei Let's Encrypt (Port 80 und 443 offen). Im Firmennetz stellt Caddy es mit einer eigenen CA aus, oder Sie nutzen ein Firmenzertifikat. |
| Docker | Docker Engine mit Compose-Plugin. Der Installer richtet es ein, wenn es fehlt. |
| Download | Der Installer lädt alles selbst. Von Hand brauchen Sie `pakt-deploy-<Version>.zip` und das Archiv `pakt-<Version>-amd64.tar` oder `-arm64.tar`, je mit `.sig`. |
| Arbeitsplätze | Pakt ist für Computer ausgelegt (ab 1024 Pixel Breite), nicht für Handys. |

## Installation

### Schnellstart (Debian/Ubuntu)

Als root auf dem Server (oder mit `sudo`):

```sh
curl -fLO https://github.com/Tytosoft/Pakt/releases/latest/download/pakt-installer.sh
sudo bash pakt-installer.sh
```

Der Installer

1. prüft, ob er alle Adressen erreicht (GitHub: `github.com` und `release-assets.githubusercontent.com`, apt-Quellen, Docker Hub, bei fehlendem Docker `download.docker.com`),
   und fragt bei Bedarf nach einem Proxy oder der CA der TLS-Inspection,
2. lädt Installationspaket und Image-Archiv nach `/opt/pakt-download` und prüft beide Signaturen, bevor er etwas entpackt,
3. entpackt nach `/opt/pakt` und startet `deploy/server-setup.sh`, das die Fragen stellt, den Server einrichtet
   und Pakt mit HTTPS startet.

Am Ende nennt er die Adresse und den Einrichtungscode. Weiter geht es unter „Nach der Installation“.

Der Installer spricht Englisch; mit `--lang de` (oder der Umgebungsvariablen `PAKT_LANG=de`) spricht er Deutsch. Eigene
Schalter des Laders: `--proxy`, `--proxy-ca`, `--lang`; alles andere reicht er an `deploy/server-setup.sh` weiter.
`sudo bash pakt-installer.sh --help` nennt alle Schalter.

Im Terminal zeigt der Installer jeden Schritt mit einem Fortschrittsbalken und Farben; die Ausgabe der Befehle landet
in `/var/log/pakt-installer.log` (nur für root lesbar), und scheitert ein Schritt, erscheinen die letzten Zeilen. In
Logs, Pipes und CI, mit `NO_COLOR`, `TERM=dumb` oder `--yes` gibt er stattdessen eine schlichte Zeile je Schritt aus.

### Die Fragen

Mit Terminal fragt das Skript alles, was Sie nicht als Schalter angeben. Die Vorgabe steht in eckigen Klammern, die
Eingabetaste übernimmt sie.

| Frage | Auswahl |
|---|---|
| Wo steht der Server? | Firmennetz oder Internet. Im Firmennetz bleiben Firewall, SSH und Zeitzone unangetastet. Im Internet härtet das Skript den Server (Firewall eingehend nur der SSH-Port laut `sshd -T`, 80 und 443; vorhandene ufw-Regeln bleiben; fail2ban). |
| FQDN | Der DNS-Name von Pakt, z. B. `pakt.example.com`. Eine IP-Adresse ist nicht erlaubt. |
| TLS (nur im Firmennetz) | Interne CA (Caddy stellt das Zertifikat aus) oder Firmenzertifikat (Sie geben Kette und privaten Schlüssel an). Auf einem öffentlich erreichbaren Server fragt das Skript nicht, dort gilt Let's Encrypt. |
| Port | Vorschlag 443. Ist er belegt, schlägt das Skript einen freien vor. Im Internet gilt immer 443. |
| Ausgehende Verbindungen | Das Skript prüft vorab, ob apt-Quellen und Docker Hub erreichbar sind. apt-Quellen prüft es mit ihrem eigenen Schema und Port, z. B. `http://mirror.corp.example:3142`. Sonst fragt es nach einem Proxy. |
| Schlüssel für die Datensicherung | Das Skript erzeugt ein Schlüsselpaar und lässt Sie den privaten Schlüssel bestätigen, oder Sie fügen einen vorhandenen `age1…` ein. Der private Schlüssel steht nie in einer Datei und nie im Protokoll. Bewahren Sie ihn im Passwortmanager auf. |
| Wartung | Pakete jetzt aktualisieren (Vorgabe ja). Dazu automatische Sicherheitsupdates (unattended-upgrades, täglich) und der Neustart um 04:30, wenn ein Update ihn verlangt. Im Firmennetz sind beide aus (Vorgabe nein), im Internet an (Vorgabe ja). |
| SSH-Schlüssel (nur im Internet, unter Wartung) | Öffentlicher SSH-Schlüssel für die Anmeldung. Leer lassen überspringt die Frage. Mit Schlüssel schaltet das Skript die Anmeldung mit Passwort ab, ohne ihn bleibt SSH unverändert. |

### Firmennetz: Proxy, TLS-Inspection, Stammzertifikat

Brauchen die Server einen Proxy, geben Sie ihn beim Lader an oder beantworten die Frage danach:

```sh
sudo bash pakt-installer.sh --proxy http://proxy.corp.example:3128 --proxy-ca /root/corp-ca.pem
```

`--proxy-ca` ist die CA Ihrer TLS-Inspection (PEM). Zugangsdaten stehen besser nicht in der Befehlszeile (sichtbar in
der Prozessliste), geben Sie sie bei der Frage ein. Sonderzeichen im Passwort schreiben Sie prozentcodiert (`@` als `%40`).
Der Installer richtet den Proxy so ein:

- **apt:** `/etc/apt/apt.conf.d/95pakt-proxy`; direkt erreichbare Quellen (interner Spiegel) stehen mit `DIRECT` darin.
- **Docker:** ein Drop-in, das auf `/etc/pakt/docker-proxy.env` zeigt (Rechte 0600). Docker braucht dafür einen Neustart;
  laufen schon andere Container, fragt das Skript vorher, ohne Terminal bricht es ab, ohne etwas zu ändern.
- **Pakt:** `PAKT_PROXY` in `deploy/.env` (Mail, Microsoft, Tickets).
- **TLS-Inspection:** Die CA kommt mit `update-ca-certificates` ins System.

**Interne CA.** Bei TLS mit interner CA vertrauen die Arbeitsplätze dem Zertifikat erst, wenn sie das Stammzertifikat
kennen. Der Installer legt es nach `/opt/pakt/pakt-root-ca.crt`. Verteilen Sie es per GPO oder MDM, auf den
eigenen Rechner z. B. mit `scp root@pakt.example.com:/opt/pakt/pakt-root-ca.crt .`. Installieren Sie es vor dem
Einrichtungsassistenten: Passkeys gehen erst mit dem Stammzertifikat, bis dahin hilft eine Authenticator-App.

### Automatisiert installieren

Ohne Terminal stellt der Installer keine Fragen. Dann gelten die Schalter und diese Vorgaben: `--location internet` mit
Let's Encrypt, Port 443, Pakete aktualisieren, automatische Sicherheitsupdates mit Neustart um 04:30. Im Firmennetz
bleiben automatische Updates und Neustart aus, bis Sie `--auto-updates yes` bzw. `--auto-restart yes` setzen, und die
interne CA ist die Vorgabe. Eine vorhandene `deploy/.env` liefert Werte, die den Vorgaben vorgehen.

```sh
sudo bash pakt-installer.sh --location intranet --domain pakt.example.com --tls custom \
  --certificate /root/pakt.crt --cert-key /root/pakt.key --backup-key age1… --yes
```

`--dry-run` fragt nur und gibt die Entscheidungen als `SCHLUESSEL=wert` aus, ohne etwas zu ändern und ohne root.
Alle Schalter (auch `bash deploy/server-setup.sh --help`):

| Schalter | Wirkung |
|---|---|
| `--location intranet\|internet` | Internes Netz oder öffentlich erreichbarer Server. Wird als `PAKT_ORT` in `deploy/.env` gespeichert. |
| `--domain NAME` | FQDN der Instanz. Der DNS-Name muss auf den Server zeigen. Keine IP-Adresse. |
| `--tls internal\|custom\|letsencrypt` | Interne CA von Caddy, eigenes Zertifikat oder Let's Encrypt. |
| `--tls-internal` | Alter Name für `--tls internal`. |
| `--certificate DATEI`, `--cert-key DATEI` | Zertifikatskette und privater Schlüssel (PEM) für `--tls custom`. |
| `--port N` | HTTPS-Port. Standard 443. Im Internet immer 443. |
| `--backup-key AGE` | Öffentlicher age-Schlüssel für die verschlüsselte Datensicherung. |
| `--backup-key-generate` | Schlüsselpaar erzeugen. Nur mit Terminal. |
| `--ssh-key "ssh-…"` | Öffentlicher SSH-Schlüssel. Danach ist nur noch die Anmeldung mit Schlüssel möglich. Nur mit `--location internet`. |
| `--updates yes\|no` | Pakete jetzt aktualisieren. Standard ja. |
| `--auto-updates yes\|no` | Automatische Sicherheitsupdates (unattended-upgrades, täglich). Standard: Internet ja, außer mit `--updates no --auto-restart no`; Firmennetz nein. |
| `--auto-restart yes\|no` | Neustart um 04:30, wenn ein Sicherheitsupdate ihn verlangt. Standard: Internet ja, Firmennetz nein. `yes` schaltet die automatischen Sicherheitsupdates mit ein. |
| `--proxy URL` | Ausgehender HTTP(S)-Proxy. |
| `--proxy-ca DATEI` | CA der TLS-Inspection (PEM). |
| `--lang en\|de` | Sprache. Standard Englisch. |
| `--yes` | Keine Rückfrage vor dem Start. |
| `--dry-run` | Nur fragen und prüfen, Entscheidungen ausgeben. |
| `--archive DATEI` | Images aus dem Download (`pakt-<Version>-<amd64\|arm64>.tar`, Signatur `.sig` daneben). |
| `--image NAME`, `--version X.Y.Z` | Fertige Images aus einer Registry statt aus dem Archiv. |
| `--registry-user NAME` | Anmeldung an einer privaten Registry. Das Token kommt als erste Zeile über stdin. |
| `--source ORDNER` | Entpacktes Installationspaket. Standard `/opt/pakt`. |
| `--rclone DATEI`, `--rclone-target remote:pfad` | Kopie der Sicherung an ein zweites Ziel. |
| `--no-firewall` | Firewall nicht anfassen. |

### Andere Systeme und Windows Server

Pakt läuft in Linux-Containern. Auf Windows Server richten Sie eine Linux-VM ein (Debian 13 oder Ubuntu 24.04, z. B.
mit Hyper-V) und installieren darin wie oben; der Installer läuft nicht unter Windows.

Auf anderen Linux-Systemen oder bei fertigem Paket geht es ohne Lader. Paket nach `/opt/pakt` entpacken, Archiv und
`.sig` daneben legen und als root starten:

```sh
cd /opt/pakt
deploy/server-setup.sh --domain pakt.example.com --backup-key age1… --archive pakt-1.0.0-amd64.tar
```

Ganz von Hand (ohne die Skripte):

1. Archiv laden (vorher Signatur prüfen, siehe unten): `docker load -i pakt-1.0.0-amd64.tar`
2. `cp deploy/.env.example deploy/.env && chmod 600 deploy/.env` und eintragen: `PAKT_DOMAIN`, drei Passwörter (Buchstaben und
   Ziffern, mind. 24 Zeichen, z. B. `openssl rand -base64 36 | tr -dc 'A-Za-z0-9'`), `PAKT_HEALTH_TOKEN` für das Monitoring,
   `PAKT_VERSION=1.0.0` und `BACKUP_AGE_RECIPIENT`. `PAKT_IMAGE` bleibt leer.
3. Das Schlüsselpaar für die Datensicherung entsteht nicht auf dem Server:
   `docker run --rm --entrypoint age-keygen pakt-backup:1.0.0`. Die Zeile `# public key: age1…` gehört nach
   `BACKUP_AGE_RECIPIENT`. Die Zeile `AGE-SECRET-KEY-1…` ist der private Schlüssel: in den Passwortmanager, nicht auf den
   Server. Ohne ihn lässt sich keine Sicherung lesen, auch nicht von jemandem, der den Server übernommen hat.
4. Starten (mit Quelltext statt Paket: `up -d --build`):

   ```sh
   docker compose -f deploy/compose.yaml --env-file deploy/.env up -d
   ```

5. Einrichtungscode lesen:

   ```sh
   docker compose -f deploy/compose.yaml --env-file deploy/.env exec pakt cat /data/setup-code.txt
   ```

   So richtet nur ein, wer Zugriff auf den Server hat. Der Code gilt bis zum nächsten Start; nach der Einrichtung
   löscht Pakt die Datei.

**Signatur prüfen.** Jede Datei im Download ist signiert (`.sig`), der öffentliche Schlüssel liegt als
`deploy/cosign.pub` im Paket. `deploy/server-setup.sh` und `deploy/update.sh` prüfen von selbst; von Hand:

```sh
base64 -d < pakt-1.0.0-amd64.tar.sig > /tmp/sig && openssl dgst -sha256 -verify deploy/cosign.pub -signature /tmp/sig pakt-1.0.0-amd64.tar
```

Ohne Assistenten (automatisierte Installation) setzen Sie `PAKT_ADMIN_BOOTSTRAP=1`: Pakt legt dann das Konto `admin` mit
zufälligem Passwort an und schreibt es nach `/data/initial-credentials.txt` (nach dem Notieren löschen). Mit `PAKT_DEMO=1` entstehen
Beispieldaten samt Zugängen in derselben Datei. Unter Windows laufen die Skripte in Git Bash oder WSL.

## Nach der Installation

1. `https://<Name>` öffnen und den Einrichtungscode eingeben. Der Assistent legt Firma und ersten Administrator an,
   richtet den Passkey ein und fragt nach Mailserver und Microsoft (beides auch später). Die Übersicht zeigt unter
   „Einrichtung zu … %“, was noch fehlt.
2. **Struktur übernehmen** (mit Agent): **Verwaltung → Anbindungen → Agent anlegen** ([agent.md](agent.md)), dann
   **Verwaltung → Bestand übernehmen**: OUs als Bereiche, Konten als Personen, Gruppen als Rechte. Ohne Agent geht es mit
   **Verwaltung → Import** aus Excel (CSV). Ein **Standardpaket** (Microsoft-365-Lizenzen, Portale, Ausstattung) lässt sich übernehmen.
3. **Absichern:** zweiten Administrator anlegen (erst dann greift das Vier-Augen-Prinzip), beide in eine Kontogruppe mit
   **Nur Passkey** aufnehmen, die Verwaltung unter **Verwaltung → Betrieb** auf Firmennetz oder VPN beschränken
   ([security.md](security.md)). Konten, die Administratoren anlegen, bekommen ein Startpasswort, das die Person beim
   ersten Anmelden ändern muss.
4. **Vor dem Go-live:** **Verwaltung → Einrichtung → Jetzt prüfen** (siehe „Selbstprüfung“). Beispieldaten entfernen Sie
   unter **Verwaltung → Einrichtung → Beispieldaten**.

## Selbstprüfung

**Verwaltung → Einrichtung → Jetzt prüfen** oder auf dem Server:

```sh
docker compose -f deploy/compose.yaml --env-file deploy/.env exec pakt /app/server self-check
```

Geprüft werden Uhrzeit (gegen Datenbank und Außenwelt), Adresse, DNS, HTTPS und Zertifikat, Mailserver,
Ticketsystem, Microsoft und Agenten, die Rechte der Datenbankrolle (Row-Level Security, Protokoll nur
anhängend), die Protokollkette, Datensicherung und Wiederherstellungstest, Startpasswörter, Administratoren
und ihr zweiter Faktor, Beispieldaten, Zugangsdateien und die Version. Der Befehl endet mit 1, wenn etwas
fehlschlägt, mit 0 bei „ok“ oder nur Hinweisen; die Seite zeigt zu jedem Punkt, was zu tun ist.

## Einstellungen im Programm

Mailserver, Teams, Ticketsystem, Microsoft und Fristen pflegen Administratoren unter **Verwaltung →
Einstellungen**; sie gelten sofort, ohne Neustart.

- Passwörter und Schlüssel liegen mit dem Hauptschlüssel verschlüsselt in der Datenbank und werden nie wieder
  angezeigt. Ändert sich das Ziel (Server, Adresse, Mandant), muss das Geheimnis neu eingegeben werden, damit
  niemand ein hinterlegtes Passwort an einen fremden Server schicken lassen kann.
- **Verbindung prüfen** je Abschnitt, beim Mailserver mit Testmail.
- Änderungen an der Anmeldung mit Microsoft bestätigt ein zweiter Administrator.
- Reihenfolge: im Programm gespeichert, sonst Umgebungsvariable. „Zurück auf Umgebungsvariablen“ löscht den
  gespeicherten Abschnitt. `PAKT_SETTINGS_LOCKED=1` sperrt die Seite; dann gelten nur die Variablen.

## Beispieldaten entfernen

**Verwaltung → Einrichtung → Beispieldaten** entfernt in einem Schritt, was die Beispieldaten angelegt haben
(Personen, Rollen, Rechte, Anträge, Konten, Agent). Echte Daten bleiben; hängt etwas Echtes an einem
Beispieleintrag (z. B. eine Person an einem Bereich), bleibt auch dieser und wird genannt. Das Protokoll bleibt
vollständig. Vorher sichern; der Schritt lässt sich nur über die Sicherung rückgängig machen.

## Aktualisieren

| Was | Befehl |
|---|---|
| neue Version aus dem Download | `deploy/update.sh file pakt-<Version>-amd64.tar` |
| Version aus einer Registry | `deploy/update.sh stable` (oder `preview`, eine Version wie `1.0.1`) |
| nur Sicherheitsupdate der eigenen Reihe | `deploy/update.sh security` |
| nur PostgreSQL und Caddy | `deploy/update.sh base` |

Jedes Update sichert zuerst, probt die Migrationen an einer Kopie der Datenbank und geht bei einem Fehler von selbst auf
die vorige Version zurück. Einzelheiten stehen unten.

Versionen, Kanäle und Zeiträume: [releases.md](releases.md). Welche Version läuft und ob es ein Update gibt,
steht unten links in der Navigation (das Update sehen Administratoren).

**Aus dem Download (Installationspaket).** Archiv und Signatur der neuen Version auf den Server legen, dann:

```sh
deploy/update.sh file pakt-1.0.0-amd64.tar
```

Das Skript prüft die Signatur (mit `openssl`, ohne Netz), lädt die Images und macht dann dasselbe wie unten
ab Schritt 2: Sicherung, Probelauf der Migrationen, Umstellen, Rückweg bei Fehler.

Ohne Registry (`PAKT_IMAGE` leer, so richtet der Installer ein) holen `stable`, `preview`, `security` und eine
Versionsnummer keine Images: Sie fragen nur den Update-Feed, nennen bei einer neueren Version die Dateien aus dem
GitHub-Release (`pakt-<Version>-<Architektur>.tar` und `.sig`) und enden mit Code 3, ohne etwas zu ändern.
Eingespielt wird dann mit `deploy/update.sh file …`. `deploy/update.sh base` funktioniert auch ohne Registry.

**Sicherheitsupdates automatisch.** Mit fertigen Images aus einer Registry holt dieser Aufruf nur das
Sicherheitsupdate der eigenen Reihe und endet ohne Änderung, wenn es keines gibt; geeignet für einen
nächtlichen Cron-Lauf (als root):

```sh
0 3 * * * cd /opt/pakt/deploy && ./update.sh security >> /var/log/pakt-update.log 2>&1
```

Ohne Registry meldet derselbe Lauf ein vorhandenes Sicherheitsupdate nur (Code 3, mit den Dateinamen im Log);
eingespielt wird es dann von Hand mit `deploy/update.sh file …`.

**Mit fertigen Images aus einer Registry.** In `deploy/.env` stehen `PAKT_IMAGE` (z. B. `ghcr.io/example/pakt`)
und `PAKT_VERSION`. Zum Release gehört `cosign.pub`; die Datei nach `deploy/cosign.pub` legen und ihren
Inhalt auf einem zweiten Weg abgleichen (z. B. mit dem Repository). Dann:

```sh
deploy/update.sh stable        # oder: security, preview, eine Version wie 1.0.1
```

Das Skript

1. holt die Images `pakt` und `pakt-backup` der neuen Version und prüft ihre Signatur mit cosign
   (ohne `cosign.pub` nur mit Hinweis),
2. sichert sofort (verschlüsselt, mit Wiederherstellungstest); scheitert die Sicherung oder der Test, bricht es ab,
   ohne etwas zu ändern,
3. kopiert die Datenbank nach `pakt_update_check` und spielt dort die Migrationen der neuen Version ein
   (`server migrate-only`); schlägt das fehl, bricht es ab, ohne etwas zu ändern,
4. stellt um und wartet, bis die neue Version antwortet (`server healthcheck --ready`, Standard 180 Sekunden),
5. holt danach PostgreSQL und Caddy neu, innerhalb ihrer Hauptversion (`postgres:18`, `caddy:2`), und startet sie
   mit dem neuen Image (abschaltbar mit `UPDATE_BASE=0`),
6. antwortet die neue Version nicht, stellt es die vorige wieder ein.

**Nur PostgreSQL und Caddy** (Sicherheitsupdates dieser Images, ohne neue Pakt-Version):

```sh
deploy/update.sh base
```

Die Tags ohne Nebenversion bekommen Sicherheitsupdates nur, wenn neu gezogen wird; ohne diesen Schritt bliebe
ein Server auf der PostgreSQL-Version seiner Einrichtung. Die Selbstprüfung meldet eine veraltete Version
(Abschnitt Datenbank, „PostgreSQL-Version“). Stand 26.11.2026: mindestens 18.7 (Sicherheitsupdate vom
12.11.2026 mit 52 CVEs, darunter CVE-2026-6460).

Der Rückweg funktioniert, weil Migrationen das Schema nur **erweitern** (neue Tabellen und Spalten,
nichts löschen oder umbenennen; ein Test prüft das bei jedem Bau). Die vorige Version läuft deshalb auch mit
der neueren Datenbank und meldet das im Log. Entfernen und Umbenennen kommt frühestens ein Release später
(„expand/contract“). Eine Wiederherstellung aus der Sicherung ist nur nötig, wenn Daten beschädigt wurden.

Auf Windows Server läuft das Skript in der Linux-VM, in der auch Pakt läuft; es braucht nur `docker` und `sh`.

**Aus dem Quelltext:**

```sh
git pull
docker compose -f deploy/compose.yaml --env-file deploy/.env up -d --build
```

Migrationen laufen beim Start automatisch; vorher von Hand sichern (siehe unten).

**Hinweis auf neue Versionen.** Mit `PAKT_UPDATE_FEED` (Adresse der `update.json` aus dem Release) fragt Pakt
einmal am Tag nach neuen Versionen. Mit hinaus geht nur `pakt/<Version>` im User-Agent. Gibt es eine neuere,
zeigt **Verwaltung → Betrieb** die Neuerungen, die Gesundheitsprüfung warnt bei Sicherheitsupdates, und die
Administratoren bekommen einmal je Version eine Benachrichtigung. Abschalten mit `PAKT_UPDATE_CHECK=0`.

**Agenten** aktualisieren sich selbst, siehe [agent.md](agent.md#selbstaktualisierung).

## Datensicherung

Der Container `backup` sichert täglich um `BACKUP_TIME` (Standard 02:30) mit `pg_dump` und prüft jede
Sicherung. Einmal pro Woche spielt er die frische Sicherung testweise in eine Wegwerf-Datenbank zurück.
Danach verschlüsselt er sie mit [age](https://age-encryption.org) für `BACKUP_AGE_RECIPIENT` und legt sie
als `pakt-<Zeit>.dump.age` ab; der Hauptschlüssel `secret.key` liegt ebenso verschlüsselt als
`secret.key.age` daneben, nie im Klartext. Sicherungen älter als `BACKUP_KEEP_DAYS` (Standard 14) werden
gelöscht. Beim ersten Start sichert er sofort.

Den Stand zeigt **Verwaltung → Betrieb** (Datensicherung, Verschlüsselung, Kopie, Wiederherstellungstest);
schlägt etwas fehl oder ist die letzte Sicherung älter als 26 Stunden, bekommen alle Administratoren
einmal am Tag eine Benachrichtigung.

**Zweites Ziel.** Gegen Plattenausfall oder einen verlorenen Server kopiert der Container jede neue
Sicherung zusätzlich:

- `BACKUP_COPY_DIR`: ein eingebundener Ordner, z. B. eine SMB- oder NFS-Freigabe (in `compose.yaml` beim
  Dienst `backup` als Volume ergänzen). Der Container läuft als root, aber ohne die Capability `DAC_OVERRIDE`:
  Der Ordner muss root (uid 0) gehören oder für ihn beschreibbar sein
- `BACKUP_RCLONE_REMOTE`: ein Ziel für rclone, z. B. `s3:example-backup/pakt`. Zugang über eine Datei
  `deploy/backup.env` mit `RCLONE_CONFIG_S3_TYPE=s3`, `RCLONE_CONFIG_S3_PROVIDER=…`,
  `RCLONE_CONFIG_S3_ACCESS_KEY_ID=…`, `RCLONE_CONFIG_S3_SECRET_ACCESS_KEY=…`, `RCLONE_CONFIG_S3_ENDPOINT=…`

Die Kopien sind verschlüsselt wie das Original; das zweite Ziel muss also nicht besonders vertrauenswürdig
sein. Alte Kopien löscht der Container nach derselben Frist.

Sofort sichern:

```sh
docker compose -f deploy/compose.yaml --env-file deploy/.env exec -e BACKUP_ONCE=1 backup sh /backup.sh
```

Der Befehl sichert einmal, testet die Wiederherstellung und endet; der Container sichert weiter nach Plan.

## Wiederherstellen

Dazu gehört der private Schlüssel (`AGE-SECRET-KEY-1…`) aus dem Tresor, z. B. als Datei `/root/pakt-key.txt`
(nach der Wiederherstellung wieder löschen).

1. Sicherungen ansehen: `docker compose ... exec backup ls -lh /backups`
2. Dienst anhalten: `docker compose ... stop pakt`
3. Einspielen (ersetzt alle Daten):

   ```sh
   docker compose -f deploy/compose.yaml --env-file deploy/.env run --rm -v /root/pakt-key.txt:/key:ro \
     --entrypoint sh backup /restore-db.sh restore /backups/pakt-2026-11-21-0230.dump.age /key
   ```

   Das Skript spielt die Sicherung zuerst in eine neue, leere Datenbank ein (in einer Transaktion), prüft sie und
   tauscht erst dann. Schlägt etwas fehl, bleibt die laufende Datenbank unverändert. Die bisherige Datenbank heißt
   danach `pakt_vor_<Zeit>`; löschen, sobald alles passt (der Befehl steht in der Ausgabe).

4. Nach einem Totalverlust zusätzlich den Hauptschlüssel entschlüsseln und zurücklegen:

   ```sh
   docker compose ... run --rm -v /root/pakt-key.txt:/key:ro --entrypoint sh backup -c 'age -d -i /key /backups/secret.key.age' > secret.key
   docker compose ... cp secret.key pakt:/data/secret.key && rm secret.key
   ```

5. Dienst starten: `docker compose ... start pakt`

Für die lokale Entwicklungsinstanz erledigt das
`tools/restore.sh --file <Datei>.dump.age --key <Pfad zum privaten Schlüssel> --yes`;
das Schlüsselpaar erzeugt dort `build.sh` beim ersten Start (`.local/backup-identity.txt`, danach an einen
sicheren Ort bringen).

## Überwachung

- `https://<Domäne>/health` antwortet ohne Anmeldung mit dem Gesamtstand (`ok`, `warn`, `fail`) und
  HTTP 503 bei `fail`. Das reicht für einfache Monitoring-Werkzeuge (Uptime Kuma, PRTG, Zabbix).
- Mit `Authorization: Bearer <PAKT_HEALTH_TOKEN>` kommen alle Einzelprüfungen dazu: Datenbank, stündliche
  Wartung, Ablauf privilegierter Rechte, Datensicherung, Verschlüsselung, Kopie, Wiederherstellungstest,
  Agenten, Ticketsystem und die Weitergabe an das SIEM.
- Der Container `pakt` hat einen eigenen Healthcheck (`docker ps` zeigt `healthy`/`unhealthy`).
  „unhealthy“ heißt: eine Prüfung schlägt fehl; Details unter **Verwaltung → Betrieb**.

Beispiel:

```sh
curl -s -H "Authorization: Bearer $PAKT_HEALTH_TOKEN" https://pakt.example.com/health
```

## Protokoll an ein SIEM

Jeder Protokolleintrag geht der Reihe nach an die eingerichteten Ziele; fällt eines aus, holt Pakt den
Rückstand nach (Stand unter **Verwaltung → Betrieb**).

| Variable | Bedeutung |
|---|---|
| `PAKT_SIEM_SYSLOG` | `tls://siem.example.com:6514` (RFC 5424 über TLS nach RFC 5425), `tcp://…` oder `udp://…` im internen Netz |
| `PAKT_SIEM_CA` | optional: Pfad zu einer PEM-Datei mit der eigenen Zertifizierungsstelle des SIEM |
| `PAKT_SIEM_WEBHOOK` | `https://…`: Liste von Ereignissen als JSON (Felder `id`, `time`, `actor`, `action`, `detail`, `hash`) |
| `PAKT_SIEM_WEBHOOK_HEADER` | z. B. `Authorization: Splunk 0000-…` |
| `PAKT_SIEM_FORMAT` | `json` (Standard) oder `hec` für den Splunk HTTP Event Collector |
| `PAKT_ANCHOR_MAIL` | Adressen (mit Komma), die täglich den Anker der Protokollkette per Mail bekommen |

Syslog nutzt die Facility `authpriv`, Fehlschläge mit Schweregrad `warning`, alles andere `notice`; die
strukturierten Daten `[pakt@32473 id="…" actor="…" hash="…"]` tragen Nummer, Handelnde und Hash.
Microsoft Sentinel und Graylog nehmen Syslog über den Azure-Monitor-Agenten bzw. einen Syslog-Input an.

Einmal am Tag hält ein Eintrag `protokoll_anker` Nummer und Hash des letzten Eintrags fest; er geht ans
SIEM und an `PAKT_ANCHOR_MAIL`. Unter **Berichte → Protokoll → Mit Anker prüfen** zeigt Pakt, ob die Kette
noch zu einem solchen Anker passt. Wer mit Zugriff auf die Datenbank Einträge umschreibt und alle Hashes
neu berechnet, fällt damit trotzdem auf.

## Sicherheit im Betrieb

- Nur Caddy ist von außen erreichbar; `PAKT_TRUST_PROXY=1` ist deshalb gesetzt (Client-Adresse aus
  `X-Forwarded-For`). Wer Pakt ohne Caddy direkt veröffentlicht, muss es entfernen.
- Pakt setzt HSTS, CSP und Cookies mit `Secure` und `__Host-`, sobald `PAKT_BASE_URL` mit `https://` beginnt.
- Updates des Hosts und von Docker regelmäßig einspielen; Images aktualisieren mit
  `docker compose ... pull` (PostgreSQL, Caddy) und `up -d --build` (Pakt).
- Zugriff anderer Systeme nur über API-Schlüssel (**Verwaltung → Anbindungen**), siehe [api.md](api.md);
  Schlüssel und Agenten lassen sich auf Netze beschränken.
- Die Verwaltung lässt sich unter **Verwaltung → Betrieb** auf Netze beschränken (Firmennetz, VPN). Wer
  sich aussperrt: `docker compose ... exec pakt /app/server admin-networks --clear`.
- Kritische Schritte verlangen eine frische Bestätigung (`PAKT_REAUTH_SECS`, Standard 600 Sekunden).
- Kontakt für Sicherheitsmeldungen über `PAKT_SECURITY_CONTACT` (erscheint unter `/.well-known/security.txt`).
- Releases prüfen: [security.md](security.md#lieferkette); `deploy/update.sh` prüft die
  Signatur der Images selbst, wenn `deploy/cosign.pub` vorliegt.
