# Sicherheit / Security

*English below.*

## Sicherheitslücke melden

Bitte melden Sie Sicherheitslücken **vertraulich** über GitHub, nicht als öffentliches Issue:
<https://github.com/Tytosoft/Pakt/security/advisories/new> (Reiter **Security** → **Report a vulnerability**).

Hilfreich sind: betroffene Version, Schritte zum Nachstellen, mögliche Auswirkung und, falls vorhanden, ein
Vorschlag zur Behebung. Bitte keine echten Personendaten mitschicken.

So geht es weiter:

- Eingangsbestätigung innerhalb von 7 Tagen.
- Einschätzung und Zeitplan für die Behebung innerhalb von 14 Tagen.
- Die Behebung erscheint als Sicherheitsupdate (Kennzeichnung „security update“ im [CHANGELOG.md](CHANGELOG.md) und im Update-Feed).
  Danach wird die Meldung als GitHub Security Advisory veröffentlicht; wer gemeldet hat, wird auf Wunsch genannt.
- Wird eine Lücke bereits ausgenutzt, hat sie Vorrang vor allem anderen.

Die Adresse unter `/.well-known/security.txt` einer Installation (`PAKT_SECURITY_CONTACT`) gehört dem Betreiber dieser
Installation, nicht dem Projekt. Lücken in Pakt selbst bitte immer über den Weg oben melden.

## Unterstützte Versionen

Jede Reihe (x.y) bekommt **5 Jahre** ab Erscheinen Sicherheitsupdates. Das Enddatum steht je Version im
[CHANGELOG.md](CHANGELOG.md) (deutsch: [CHANGELOG.de.md](CHANGELOG.de.md), „supported until …“) und unter Verwaltung → Betrieb. Einzelheiten:
[docs/de/releases.md](docs/de/releases.md). Bedrohungsmodell und Schutzmaßnahmen: [docs/de/security.md](docs/de/security.md).

---

## Reporting a vulnerability

Please report vulnerabilities **privately** via GitHub, not as a public issue:
<https://github.com/Tytosoft/Pakt/security/advisories/new> (tab **Security** → **Report a vulnerability**).

Useful details: affected version, steps to reproduce, possible impact and, if you have one, a suggested fix. Please do
not include real personal data.

What happens next:

- Acknowledgement within 7 days.
- Assessment and a timeline for the fix within 14 days.
- The fix ships as a security update (marked "security update" in [CHANGELOG.md](CHANGELOG.md) and in the update feed). The report
  is then published as a GitHub Security Advisory; reporters are credited if they wish.
- Vulnerabilities that are already being exploited take priority over everything else.

The address under `/.well-known/security.txt` of an installation (`PAKT_SECURITY_CONTACT`) belongs to whoever runs that
installation, not to the project. Please always report vulnerabilities in Pakt itself through the channel above.

## Supported versions

Each release series (x.y) receives security updates for **5 years** from its release. The end date is listed per
version in [CHANGELOG.md](CHANGELOG.md) ("supported until …") and under Administration → Operations. Details:
[docs/releases.md](docs/releases.md). Threat model and safeguards: [docs/security.md](docs/security.md).
