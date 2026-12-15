# Löschkonzept Pakt

[English version](../retention.md)

Stand: 20.11.2026. Gilt für die Daten, die Pakt selbst speichert (PostgreSQL und Datenordner).
Die Fristen stehen unter **Berichte → Datenschutz** und lassen sich dort von Administratoren ändern.
Die stündliche Wartung setzt sie um (Eigentümerrolle der Datenbank, nicht die Betriebsrolle).

## Zweck und Rechtsgrundlage

Pakt verwaltet Zugriffsrechte: wer was beantragt, wer freigibt, wer umsetzt, wer regelmäßig prüft.
Rechtsgrundlagen sind die Durchführung des Beschäftigungsverhältnisses (§ 26 BDSG bzw. Art. 88 DSGVO,
Art. 6 Abs. 1 lit. b DSGVO), die Pflicht zur Sicherheit der Verarbeitung (Art. 32 DSGVO) und
Nachweispflichten (Art. 5 Abs. 2 DSGVO, ISO 27001, NIS2).

## Datenarten und Fristen

| Daten | Inhalt | Frist | Wie gelöscht |
|---|---|---|---|
| Stammdaten der Personen | Name, E-Mail, Personalnummer, Kostenstelle, Standort, Vertragsart, Vorgesetzte, Sponsor | **24 Monate nach dem Austritt** (einstellbar 6 bis 120) | anonymisiert: Platzhalter „Gelöschte Person 12“, Bereich, Abteilung und Daten bleiben für Statistik und Protokoll |
| Rechte und Rollen | Soll und Wirksamkeit je Person | beim Austritt entzogen | gelöscht; was übrig bleibt, hängt am anonymisierten Platzhalter |
| Anträge, Rückfragen, Entscheidungen | Begründungen, Kommentare, Gründe für Ablehnungen | mit der Person | Freitexte durch „(gelöscht)“ ersetzt |
| Rezertifizierungen | Entscheidungen und Notizen | mit der Person | Notizen geleert |
| IT-Aufgaben | Name, Kennungen, Konten, Notizen | mit der Person | Name ersetzt, Kennungen und Notizen geleert |
| Konten in Pakt | Benutzername, Anzeigename, E-Mail, Anmeldewege | beim Austritt gesperrt, mit der Person anonymisiert | umbenannt, gesperrt; Sitzungen, Passkeys, Wiederherstellungscodes, Vertretungen gelöscht |
| Momentaufnahmen aus den Zielsystemen | Konten, Gruppen, Ordnerrechte, Postfachrechte | bis zur nächsten Lieferung (in der Regel 15 Minuten) | jede Lieferung ersetzt die vorige |
| Benachrichtigungen | Betreff, Text, Link | **12 Monate** (einstellbar 1 bis 60) | gelöscht |
| Protokoll | wer, wann, was (mit Namen) | **120 Monate** (einstellbar 12 bis 240) | ganze Monate gelöscht, siehe unten |
| Sitzungen, Fehlversuche, Anmeldevorgänge | Token-Hash, Adresse, Browser | 1 Tag | gelöscht |

## Protokoll und Hash-Kette

Das Protokoll ist nur anhängend; jeder Eintrag trägt den Hash seines Vorgängers. Es enthält Namen, weil
es nachweisen soll, wer was getan hat. Es bleibt deshalb länger als die Stammdaten und wird nicht
anonymisiert (Nachweiszweck, Art. 17 Abs. 3 lit. b und e DSGVO). Nach der Frist löscht die Wartung
ganze Monate. Damit die Kette prüfbar bleibt, merkt sich ein Anker Nummer und Hash des letzten
gelöschten Eintrags; die Prüfung beginnt dort. Die Anonymisierung selbst steht ohne Namen im Protokoll
(„Person #12 nach 24 Monaten anonymisiert“).

## Auskunft (Art. 15 DSGVO)

Unter **Berichte → Datenschutz** (oder auf der Personenseite) erzeugt Pakt eine Auskunft als JSON:
Stammdaten, Rechte, Rollen, Anträge mit Rückfragen, Rezertifizierungen, IT-Aufgaben, Konten in
den Zielsystemen und in Pakt sowie die Protokolleinträge, die den Namen nennen. Erstellen dürfen
Administratoren, wer im Bereich „Verwalten“ hat und wer die Zusatzstufe „Datenschutz“ hat. Jede
Auskunft steht im Protokoll.

## Sicherungen

Datensicherungen der Datenbank enthalten ältere Stände. Sie sollen höchstens 30 Tage aufbewahrt werden,
damit gelöschte Daten nicht länger als nötig vorhanden sind. Nach einer Wiederherstellung läuft die
Wartung beim Start und setzt die Fristen erneut um.
