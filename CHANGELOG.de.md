# Änderungen an Pakt

Neueste Version oben. Dies ist die deutsche Übersetzung von [CHANGELOG.md](CHANGELOG.md); Pakt zeigt die Notizen der
installierten Version unter Verwaltung → Betrieb, und der Update-Feed entsteht aus der englischen Datei. Ein Test hält
die Versionen beider Dateien gleich. Unterstützungszeiträume: [docs/de/releases.md](docs/de/releases.md).

## Unveröffentlicht

- **Prüfseite je Antrag**: Auswirkung, Konflikte und Freigabekette an einer Stelle. Anträge mit hohem Risiko oder
  einem Konflikt bei der Funktionstrennung lassen sich nur dort entscheiden.
- **Anträge**: Nummer, Person und Bereich stehen vorn, ein Konflikt über die ganze Breite. „Zurück zur Liste“ stellt
  Filter, Sortierung und Position wieder her, und die Prüfseite nennt, wer nach der eigenen Freigabe noch fehlt.
- **Menü**: Überschriften für die Gruppen; „Aufgaben“ heißt jetzt „Meine Aufgaben“, „Beantragen“ heißt „Neuer Antrag“.
- **Neuer Antrag**: Rechte und Rollen stehen nach Kategorien zum Aufklappen; Kacheln und Tabelle gibt es weiter unter
  „Ansicht“. „Zum Antrag“ öffnet die Antragsübersicht mit Formular als Seitenfenster, Fehler stehen direkt am Feld.
  Die Person findet man über Name, Personalnummer oder Bereich, Person und „Zum Antrag“ bleiben beim Scrollen sichtbar,
  und die Eingaben überstehen einen Seitenwechsel.
- **Antragsübersicht**: Eine Zusammenfassung zeigt Umfang, Kosten pro Monat und Jahr, die kürzeste Laufzeit und
  den Stand der Konfliktprüfung. Inhalte von Rollen zählen mit, Rechte ohne hinterlegten Preis werden genannt.
- **Katalog**: Kacheln zeigen Titel, Status, Risiko und Preis; Freigabekette, Owner und Inhalt klappen unter „Details“ auf.
- **Übersicht**: Zahlen, die Handlung verlangen, sind breiter und größer. Selbst angepasste Anordnungen bleiben unverändert.
- **IT-Aufgaben**: Die Person steht einmal über ihren Aufgaben, darunter benannte Spalten für Aufgabe, Zielkonto und
  Status. Die Zeile unter dem Titel zählt, was gerade gelistet ist.
- **Einrichtung**: Nach der ersten Einrichtung bleibt auf der Übersicht eine schmale Leiste, die offene
  Schutzmaßnahmen beim Namen nennt.
- **Bedienung**: Alle Menüs lassen sich mit den Pfeiltasten bedienen, die Zähler in der Navigation bleiben immer sichtbar,
  und nach einer Prüfung ist unter „Meine Aufgaben“ dieselbe Person aufgeklappt.
- **Schmale Fenster**: Konten, Rechtekatalog, Abweichungen und Kopfleiste passen sich dem Platz an; nichts liegt
  mehr übereinander oder ist mitten im Wort abgeschnitten.
- **Lesbarkeit**: größere Schrift, mehr Kontrast, sichtbare Feldrahmen; ein Status hängt nie nur an der Farbe.
- **Ladefehler**: Seiten, die ihre Daten nicht laden können, sagen das und bieten „Erneut versuchen“ an, statt endlos zu
  laden.
- **Behoben**: Die automatische Aktualisierung verlängert die Sitzung nicht mehr, eine fehlgeschlagene Abmeldung wird
  gemeldet und lässt sich wiederholen, ein Antrag enthält nur die geprüfte Auswahl, die einen Ladefehler jetzt
  übersteht, und die Übersicht zeigt Ladefehler.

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
