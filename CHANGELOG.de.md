# Änderungen an Pakt

Neueste Version oben. Dies ist die deutsche Übersetzung von [CHANGELOG.md](CHANGELOG.md); Pakt zeigt die Notizen der
installierten Version unter Verwaltung → Betrieb, und der Update-Feed entsteht aus der englischen Datei. Ein Test hält
die Versionen beider Dateien gleich. Unterstützungszeiträume: [docs/de/releases.md](docs/de/releases.md).

## 1.0.0 – 2026-12-15 (supported until 2031-12-15)

Erste öffentliche Version von Pakt als Open Source unter der GNU Affero General Public License 3.0.

- **Zugriffe beantragen und freigeben**: Katalog mit Warenkorb, Freigabeketten (Führungskraft, Verantwortliche, IT,
  beliebig viele Schritte), Vier-Augen-Prinzip; niemand entscheidet über den eigenen Antrag.
- **Umsetzung**: Freigegebene Rechte werden zu Aufgaben für die IT, zu Tickets in Jira, Zammad, ServiceNow oder
  OTRS/Znuny oder setzt der Agent selbst um; ein Recht gilt erst, wenn es umgesetzt ist.
- **Abgleich**: Der Agent liest Active Directory, Entra ID, Dateiserver und Exchange Online und zeigt Zugriffe ohne
  Antrag, verwaiste Konten und lange ungenutzte Rechte.
- **Mein Team**: Führungskräfte sehen nur ihre eigenen Leute, melden Eintritte und Austritte und bekommen zu jedem
  Austritt eine Checkliste.
- **Eintritt und Austritt**: Checklisten, Schlüssel, Zutrittskarten, Geräte, Microsoft-365-Lizenzen und Kosten je
  Bereich; Standardpaket je Funktion und Bereich.
- **Rezertifizierung**: regelmäßige Prüfung durch die Verantwortlichen, mit Vorschlägen für ungenutzte Rechte.
- **Nachweise**: manipulationssicheres Protokoll (Hash-Kette), Prüfbericht als PDF, SIEM-Export, Löschfristen nach
  DSGVO.
- **Anmeldung und Sicherheit**: Passkeys, Authenticator-App, Microsoft Entra ID (OIDC), „nur Passkey“ je Gruppe,
  Row-Level Security in PostgreSQL, signierte Releases, verschlüsselte tägliche Sicherung mit wöchentlichem
  Wiederherstellungstest.
- **Betrieb**: Installer für Debian und Ubuntu mit Fortschrittsanzeige (Englisch, Deutsch mit `--lang de`), auch hinter
  Proxy und TLS-Inspektion; `deploy/update.sh` sichert vorher, prüft die Migrationen an einer Kopie und geht bei einem
  Fehler von selbst zurück.
- **Oberfläche** auf Englisch und Deutsch, mehrere Firmen und Bereiche in einer Installation.
