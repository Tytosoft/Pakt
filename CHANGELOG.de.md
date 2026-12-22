# Änderungen an Pakt

Neueste Version oben. Dies ist die deutsche Übersetzung von [CHANGELOG.md](CHANGELOG.md); Pakt zeigt die Notizen der
installierten Version unter Verwaltung → Betrieb, und der Update-Feed entsteht aus der englischen Datei. Ein Test hält
die Versionen beider Dateien gleich. Unterstützungszeiträume: [docs/de/releases.md](docs/de/releases.md).

## 1.0.1 – 2026-12-22 (supported until 2031-12-15)

Diesmal geht es vor allem um den Alltag. Beantragen und Freigeben war umständlicher als nötig, und in kleineren
Fenstern sind einige Seiten auseinandergefallen.

- Jeder Antrag hat jetzt eine eigene Prüfseite mit Auswirkungen, Konflikten und Freigabekette. Anträge mit hohem Risiko
  oder einem Konflikt bei der Funktionstrennung lassen sich nur noch dort entscheiden, nicht mehr nebenbei in der Liste.
- „Zurück zur Liste“ führt wirklich zurück: Filter, Sortierung und Position sind noch da. Unter „Meine Aufgaben“ bleibt
  die Person aufgeklappt, an der man gerade war.
- „Beantragen“ heißt jetzt „Neuer Antrag“ und ist nach Kategorien sortiert. Wer die Kacheln oder die Tabelle lieber
  mochte, findet beides unter „Ansicht“.
- Die Person lässt sich über Name, Personalnummer oder Bereich suchen. Die Eingaben bleiben stehen, wenn man zwischendurch
  auf einer anderen Seite etwas nachsieht.
- Vor dem Absenden zeigt eine Übersicht, was beantragt wird, was es im Monat und im Jahr kostet und ob sich Rechte in die
  Quere kommen.
- IT-Aufgaben sind nach Person sortiert. Aufgabe, Zielkonto und Status haben eigene Spalten.
- Nach der ersten Einrichtung schrumpft die große Karte auf der Übersicht zu einer schmalen Leiste. Sie nennt weiterhin,
  was noch fehlt, zum Beispiel Zwei-Faktor-Anmeldung, ein zweiter Administrator oder HTTPS.
- Konten, Rechtekatalog und Abgleich überlappen in schmalen Fenstern nicht mehr. Die kleinste unterstützte Breite bleibt
  bei 1024 Pixeln.
- Die Schrift ist größer und kontrastreicher, Menüs lassen sich mit den Pfeiltasten bedienen, und neben der Farbe eines
  Status steht immer ein Symbol oder ein Wort.
- Behoben: Die Übersicht hat sich im Hintergrund aktualisiert und damit unbenutzte Sitzungen offen gehalten. Jetzt enden
  sie pünktlich.
- Behoben: Das Abmelden konnte fehlschlagen, ohne dass man es merkte. Pakt sagt das jetzt und lässt es wiederholen.
- Behoben: Ein Antrag konnte etwas anderes enthalten als die Auswahl, die gerade auf Konflikte geprüft worden war.
- Behoben: Manche Seiten haben endlos geladen, wenn der Server nicht antwortete. Jetzt erscheint ein Fehler mit
  „Erneut versuchen“.
- Behoben: Auf langsamen Rechnern konnte der Cursor beim Tippen des Passworts zurückspringen. Der Rest stand dann lesbar
  im Feld für den Benutzernamen.
- Für Entwickler: Die Bau- und Testskripte laufen auch mit Podman. Auf Servern bleibt es bei Docker, dort ändert sich nichts.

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
