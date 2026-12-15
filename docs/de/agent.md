# Agent für AD, Entra ID, Dateiserver und Exchange

[English version](../agent.md)

Der Agent (`tools/agent/pakt-agent.ps1`) läuft im Firmennetz und baut selbst die Verbindung zu Pakt
auf. Pakt verbindet sich nie ins Firmennetz und kennt keine Zugangsdaten für Verzeichnis, Dateiserver
oder Exchange. Der Agent meldet je Lauf eine Momentaufnahme und setzt, wenn er darf, genehmigte
Änderungen um.

## Einrichten

1. In Pakt: **Verwaltung → Anbindungen → Agent anlegen**, Haken bei „mit Einmal-Code anmelden“ lassen. Pakt
   zeigt einen **Einmal-Code** (24 Stunden gültig) und **Installationspaket herunterladen**. „darf genehmigte
   Änderungen umsetzen“ erst einschalten, wenn das Lesen eine Weile sauber läuft.
2. Auf einem Windows-Server im Netz das Paket entpacken, `agent.json` anpassen (Domäne, Dateiserver …) und als
   Administrator ausführen:

   ```powershell
   Unblock-File .\*.ps1
   .\pakt-agent-install.ps1 -Code XXXX-XXXX-XXXX-XXXX -Konto FIRMA\gmsa-pakt$
   ```

   Das Skript prüft die Signatur, kopiert nach `C:\ProgramData\Pakt`, beschränkt die NTFS-Rechte auf
   Administratoren, SYSTEM und das Dienstkonto, tauscht den Code gegen einen eigenen Schlüssel und richtet die
   geplante Aufgabe ein. Der Schlüssel entsteht erst dabei, wird nie angezeigt und liegt nur auf diesem
   Rechner. Im Paket ist kein Geheimnis.
3. Dienstkonto: am besten ein gMSA. Rechte:
   - **AD lesen**: normale Domänenbenutzerrechte reichen. Zum Umsetzen: Schreibrecht auf `member` der
     verwalteten Gruppen (delegiert auf die OU der Gruppen), zum Sperren beim Austritt
     „Konto deaktivieren“ auf die Benutzer-OU.
   - **Dateiserver**: Leserechte auf die Freigaben (der Agent liest nur ACLs, er ändert keine).
   - **Entra ID**: App-Registrierung mit Zertifikat, Anwendungsberechtigungen `User.Read.All`,
     `GroupMember.ReadWrite.All` (oder `.Read.All` nur zum Lesen), für die letzte Anmeldung
     `AuditLog.Read.All` (Entra ID P1). Modul `Microsoft.Graph`.
   - **Exchange Online**: dieselbe oder eine eigene App mit Zertifikat, Rolle „Exchange Recipient
     Administrator“. Modul `ExchangeOnlineManagement`.
4. Die geplante Aufgabe läuft alle 15 Minuten. Von Hand:
   ```
   powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File C:\ProgramData\Pakt\pakt-agent.ps1 -Config C:\ProgramData\Pakt\agent.json
   ```
   Erst mit `-NurLesen` starten und in Pakt unter **Abgleich** prüfen, ob Konten und Gruppen stimmen. Danach
   lässt sich unter **Verwaltung → Bestand übernehmen** die Struktur aus dem AD übernehmen.

**Neuer Server:** beim Agenten **Einmal-Code ausgeben**. Der bisherige Schlüssel gilt, bis der Code eingelöst
ist; je Agent gilt nur der letzte Code. Falsche Codes werden gebremst und protokolliert.

**Ohne Code** (Schlüssel `rga_…` von Hand in `agent-token.txt`): Haken entfernen, der Schlüssel erscheint einmal.

## Was der Agent meldet

| System | Inhalt |
|---|---|
| ad | Benutzer (GUID, sAMAccountName, Name, Mail, employeeID, aktiv, lastLogonTimestamp, OU, Abteilung, Titel, Vorgesetzte) und die Mitglieder der Gruppen nach Muster (`groups`, z. B. `GG_*`), auch verschachtelte Gruppen und Beschreibungen |
| entra | Benutzer (Objekt-ID, UPN, Mail, employeeId, aktiv, letzte Anmeldung) und die Mitglieder der Gruppen nach Präfix |
| files | ACL-Einträge der Ordner unter `paths` bis `depth` Ebenen, eingeteilt in Gruppe, Benutzer, „Jeder“ und ähnlich weite Gruppen, verwaiste SID, eingebaut |
| exchange | Vollzugriff, „Senden als“ und „Senden im Auftrag“ der Postfächer unter `mailboxes` (leer: alle freigegebenen Postfächer) |

Pakt ordnet Konten Personen zu: von Hand (Abgleich → Konten), sonst über die Personalnummer
(`employeeID` = Personalnummer), sonst über die E-Mail-Adresse.

## Was der Agent umsetzt

Nur IT-Aufgaben für Zielsysteme, die unter **Anbindungen → IT-Aufgaben je Zielsystem** auf „automatisch (Agent)“ stehen,
und nur für Rechte mit technischem Ziel im Rechtekatalog:

| Zielsystem | Ziel im Rechtekatalog | Befehl |
|---|---|---|
| Active Directory | Gruppe (sAMAccountName) | `Add-ADGroupMember` / `Remove-ADGroupMember` |
| Dateiserver | AD-Gruppe, die den Ordner freigibt | wie AD (AGDLP), ACLs bleiben unverändert |
| Entra ID | Anzeigename der Gruppe | `New-MgGroupMember` / `Remove-MgGroupMemberByRef` |
| Exchange | `postfach@domain:FullAccess`, `:SendAs` oder `:SendOnBehalf` | `Add-MailboxPermission`, `Add-RecipientPermission`, `Set-Mailbox -GrantSendOnBehalfTo` |
| Austritt | – | `Disable-ADAccount` |

**Grenzen des Agenten.** Bevor er etwas ändert, prüft der Agent jede Aufgabe gegen seine eigene
Konfiguration. Auch ein übernommener Pakt-Server oder ein falsch gepflegtes Ziel im Rechtekatalog kann so
nur ändern, was im Firmennetz freigegeben ist:

| Prüfung | Regel |
|---|---|
| AD- und Dateiserver-Gruppen | nur Gruppen, die zu `ad.writeGroups` passen (fehlt es: `ad.groups`), nie Gruppen mit `adminCount=1` oder eingebaute und privilegierte Gruppen (Domänen-, Organisations-, Schema-Admins, Domänencontroller, Richtlinien-Ersteller, `S-1-5-32-…` wie Administratoren, Konten-, Sicherungs-, Server-Operatoren) |
| AD-Konten | nur Konten unter `ad.searchBase`, nie Konten mit `adminCount=1`, das eingebaute Administratorkonto oder `krbtgt` |
| Entra-Gruppen | nur Gruppen mit einem Präfix aus `entra.writeGroupPrefixes` (fehlt es: `entra.groupPrefixes`), nie Gruppen, die Entra-Rollen tragen können (`isAssignableToRole`) |
| Postfächer | nur Postfächer unter `exchange.mailboxes`; ist die Liste leer, nur freigegebene Postfächer |
| Sperren beim Austritt | höchstens `maxDisablePerRun` Konten je Lauf (Standard 10); die übrigen stellt der Agent ohne Ergebnis zurück, Pakt bietet sie nach 30 Minuten erneut an |

Abgelehnte Aufgaben erscheinen unter **IT-Aufgaben** als „fehlgeschlagen“ mit dem Grund. Ohne Muster ändert der
Agent gar keine Gruppen. Die Rechte des Dienstkontos (gMSA) sollten zusätzlich nur auf die Gruppen in diesen
Mustern reichen (Delegation auf die OU der Berechtigungsgruppen statt Domänen-Admin).

Jedes Ergebnis geht an Pakt zurück; erst dann gilt ein Recht als wirksam. Fehler erscheinen als
„fehlgeschlagen“ unter **IT-Aufgaben** und lassen sich dort neu anstoßen.

## Selbstaktualisierung

Bei jedem Lauf fragt der Agent Pakt nach einer neueren Version (`GET /api/agent/update`). Gibt es eine,
lädt er sie, prüft Prüfsumme und **Signatur** (ECDSA P-256) gegen den öffentlichen Schlüssel `updateKey` aus
seiner eigenen Konfiguration, sichert sich als `pakt-agent.ps1.bak`, ersetzt sich und läuft beim nächsten
Mal mit der neuen Version. Passt die Signatur nicht, bleibt alles, wie es ist; Pakt zeigt den Grund beim
Agenten unter **Verwaltung → Anbindungen**.

- `updateKey`: Inhalt von `tools/agent/update-key.txt` aus dem Release in die Konfiguration übernehmen
  (Beispiel in `pakt-agent.example.json`). Ohne `updateKey` aktualisiert sich der Agent nicht und meldet
  nur, dass eine neue Version bereitsteht.
- Signiert wird beim Bau des Releases (`tools/agent-sign.sh`, aufgerufen von `tools/supply-chain.sh`). Der
  private Schlüssel liegt beim Herausgeber, nicht auf dem Pakt-Server: Auch wer den Server übernimmt, kann
  keinen veränderten Agenten ins Firmennetz bringen.
- Pakt prüft die Signatur ebenfalls und bietet nur gültig signierte Pakete an; veraltete Agenten erscheinen
  in der Gesundheitsprüfung und bei den Anbindungen.
- Abschalten für einen Lauf: `-KeinUpdate`. Das Konto der geplanten Aufgabe braucht Schreibrechte auf den
  Ordner des Skripts.

## Ausprobieren ohne AD

```powershell
.\tools\agent\pakt-agent.ps1 -Config .\agent.json -Simulation .\simulation.json
```

Die Simulation liest die Systeme aus einer JSON-Datei im selben Format wie die Momentaufnahme und
schreibt umgesetzte Aufgaben dorthin zurück. Der API-Test nutzt genau diesen Weg.
