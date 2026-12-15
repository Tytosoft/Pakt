# Versionen und Unterstützung

[English version](../releases.md)

## Kanäle

| Kanal | Für wen | Versionen |
|---|---|---|
| **stabil** (`stable`) | Echtbetrieb, Standard | `1.0.0`, `1.0.1`, `1.1.0` … |
| **Vorschau** (`preview`) | Testinstanzen, frühes Ausprobieren | `1.1.0-rc.1`, `1.1.0-rc.2` … |

Den Kanal wählen Administratoren unter **Verwaltung → Betrieb → Version und Updates**. Die Wahl steuert nur
die Hinweise (unten links in der Navigation und unter Verwaltung → Betrieb); aktualisiert wird mit
`deploy/update.sh` (aus dem Download: `deploy/update.sh file <Archiv>`), Sicherheitsupdates auf Wunsch
automatisch per Cron ([operations.md](operations.md#aktualisieren)). Vorabversionen erscheinen im Kanal
„stabil“ nie.

## Was die Unterstützung umfasst

Pakt ist frei und Open Source (AGPL-3.0). Gepflegt wird so:

| | Umfang |
|---|---|
| **Funktionsupdates** | kommen nur in einer neuen Reihe (x.y) |
| **Sicherheitsupdates** | für jede Reihe **5 Jahre** ab Erscheinen der Reihe |
| **Fehlerbehebungen** | 12 Monate ab Erscheinen der Reihe |

Neue Funktionen kommen nur in einer neuen Reihe (`1.1.0`, `1.2.0`); innerhalb einer Reihe (`1.0.1`, `1.0.2`) gibt es
nur Korrekturen. Wer eine Reihe nicht verlässt, bekommt deren Sicherheitsupdates bis zum Ende des Zeitraums. Pakt zeigt
das unter **Verwaltung → Betrieb → Version und Updates**.

Damit der Aufwand klein bleibt: **wenige Reihen** (Ziel: eine im Jahr, höchstens zwei). Parallel gepflegt
werden dann höchstens fünf Reihen, und nur die, die tatsächlich genutzt werden. Die meisten Sicherheitsupdates
betreffen Abhängigkeiten (Crates, Basis-Image) und sind je Reihe ein Neubau mit `tools/supply-chain.sh`.
PostgreSQL und Caddy aktualisieren Betreiber unabhängig davon mit `deploy/update.sh base`.

Der 5-Jahres-Zeitraum folgt dem Cyber Resilience Act der EU (Unterstützungszeitraum in der Regel mindestens fünf
Jahre, Sicherheitsupdates kostenlos; die Pflichten gelten ab Dezember 2027, die Meldepflicht für ausgenutzte
Lücken schon seit September 2026).

Das Datum steht je Version im Änderungsprotokoll ([CHANGELOG.de.md](../../CHANGELOG.de.md), englisches Original
[CHANGELOG.md](../../CHANGELOG.md): „supported until JJJJ-MM-TT“ = Ende der Sicherheitsupdates), im Update-Feed und
unter **Verwaltung → Betrieb**. Pakt weist 60 Tage vor dem Ende darauf hin (Gesundheitsprüfung „Unterstützung“), die
Selbstprüfung meldet eine abgelaufene Version als Fehler. Nach dem Ende läuft Pakt weiter, bekommt aber keine
Sicherheitsupdates mehr.

## Aktualisieren

```sh
deploy/update.sh stable       # neueste stabile Version
deploy/update.sh security   # nur das Sicherheitsupdate der eigenen Reihe, z. B. 1.0.0 → 1.0.1
deploy/update.sh preview      # neueste Vorschau
deploy/update.sh 1.0.1        # genau diese Version
deploy/update.sh file pakt-1.0.1-amd64.tar   # aus dem GitHub-Release, ohne Registry
```

`stable`, `preview` und `security` fragen den Update-Feed (`PAKT_UPDATE_FEED`). Ohne Registry (`PAKT_IMAGE`
leer) nennen sie nur die Dateien des GitHub-Releases und enden mit Code 3; eingespielt wird mit `file`.
Geprüft wird in jedem Fall: Signatur des Images, frische Sicherung, Migrationen an einer Kopie, Rückweg bei Fehler
(siehe [operations.md](operations.md#aktualisieren)).

## Änderungsprotokoll

[CHANGELOG.md](../../CHANGELOG.md) ist englisch. Es ist die Quelle für die Versionsgeschichte, die Pakt anzeigt, und für
den Update-Feed (`update.json`). [CHANGELOG.de.md](../../CHANGELOG.de.md) ist die deutsche Übersetzung mit denselben
Abschnitten. Jede Version beginnt mit einer Überschrift in diesem Format (auch im deutschen Änderungsprotokoll mit den
englischen Kennzeichen):

- `## 1.0.0 – 2026-12-15 (supported until 2031-12-15)` – eine neue Reihe
- `## 1.1.0 – 2027-02-01 (supported until 2032-02-01)` – die nächste Reihe
- `## 1.0.1 – 2027-02-10 (security update, supported until 2031-12-15)` – Sicherheitsupdate; das Datum der Reihe übernehmen
- `## 1.1.0-rc.1 – 2027-01-15 (preview)` – Vorschau

Das Kennzeichen „security update“ hebt die Version im Update-Feed, unter Verwaltung → Betrieb und in der
Gesundheitsprüfung hervor; „preview“ führt sie nur im Kanal Vorschau.

## Ein Release veröffentlichen

1. Version in `Cargo.toml` setzen, Abschnitt in `CHANGELOG.md` (englisch, Überschrift wie oben) und übersetzt in
   `CHANGELOG.de.md` ergänzen.
2. Agenten signieren und prüfen, `tools/third-party-licenses.py` ausführen (Lizenzen der Fremdbestandteile), alle Tests
   laufen lassen ([development.md](development.md#prüfen)).
3. **Downloads nur über GitHub.** Das Release enthält den Lader `pakt-installer.sh` (mit Signaturschlüssel) und
   `update.json`. Beide zeigen auf `https://github.com/Tytosoft/Pakt/releases/latest/download`; `PAKT_FEED_URL` wird
   `<diese Adresse>/update.json`. Zum Überschreiben (z. B. für einen Fork) `GITHUB_RELEASE_URL` setzen.
4. `PAKT_FEED_URL=https://…/update.json tools/supply-chain.sh --registry …` baut, scannt, signiert und schreibt `update.json` mit Kanälen.
   Images entstehen für **x86_64 und ARM** (`linux/amd64`, `linux/arm64`): je Architektur ein eigener Name
   (`:<Version>-amd64`, `:<Version>-arm64`) und darüber eine gemeinsame Liste unter `:<Version>`, `:stable`
   usw.; `docker pull` wählt auf jedem Server von selbst die passende Architektur. Signiert wird die Liste
   samt beiden Images (cosign `--recursive`). Als Datei liegen `pakt-<Version>-amd64.tar` und
   `pakt-<Version>-arm64.tar` im Release, Trivy prüft beide.
   Bewegliche Namen in der Registry: `:preview` für Vorabversionen, `:stable` und `:latest` nur für die
   neueste stabile Version. Auf GitHub erledigt das der Workflow `release.yml`, sobald ein Tag
   `v<Version>` gepusht wird (`git tag v1.0.1 && git push origin v1.0.1`): Images nach
   `ghcr.io/<Besitzer>/pakt` und `…/pakt-backup`, Dateien als GitHub-Release. Er braucht die Geheimnisse
   `COSIGN_KEY`, `COSIGN_PUB`, `COSIGN_PASSWORD` und `AGENT_SIGNING_KEY` (Kopf von `release.yml`) und
   erzeugt nie eigene Schlüssel.
5. **Bauen für die andere Architektur.** Den Dienst übersetzt der Bau nativ für die Zielarchitektur
   (Cross-Compilation); nur die kurzen `apt-get`-Schritte der Laufzeit-Images führt Docker in der fremden
   Architektur aus. Dafür braucht der bauende Rechner einmal die Emulation per QEMU:

   ```sh
   docker run --privileged --rm tonistiigi/binfmt --install arm64   # bis zum Neustart
   # dauerhaft unter Arch/CachyOS: pacman -S qemu-user-static qemu-user-static-binfmt
   # Debian/Ubuntu: apt install qemu-user-static binfmt-support
   ```

   Auf einem ARM-Rechner entsprechend `--install amd64`. Ohne Emulation bricht `tools/supply-chain.sh` mit
   diesem Hinweis ab; `--platforms linux/amd64` baut dann nur eine Architektur. Auf GitHub richtet der
   Workflow die Emulation selbst ein.
6. **Release prüfen.** Der Workflow lädt alle Dateien aus `release/<Version>/` ins GitHub-Release: beide Archive
   `pakt-<Version>-amd64.tar` und `pakt-<Version>-arm64.tar`, `pakt-deploy-<Version>.zip`, jeweils mit `.sig`,
   `pakt-installer.sh` mit `.sig`, `SHA256SUMS` mit `.sig`, `cosign.pub` und `update.json`. Der Lader holt Zip, Archiv
   und ihre `.sig` von dort; fehlt eine Datei, scheitert die Installation. Prüfen Sie vor dem Veröffentlichen, dass
   das Release vollständig ist.
7. **Sicherheitsupdate für die vorige Reihe**: vom Stand der Reihe abzweigen, nur die Korrektur übernehmen,
   Patch-Nummer erhöhen, `--feed <bisherige update.json>` angeben, damit neuere Versionen im Feed bleiben.
   Migrationen dürfen dabei keine Nummer belegen, die es in der neueren Reihe schon gibt.

Den Zeitraum zusagen heißt ihn einhalten: Wer ein Release veröffentlicht, plant die Sicherheitsupdates der
vorigen Reihe mit ein.
