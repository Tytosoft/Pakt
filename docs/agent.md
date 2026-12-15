# Agent for AD, Entra ID, file servers and Exchange

[Deutsche Version](de/agent.md)

The agent (`tools/agent/pakt-agent.ps1`) runs in the company network and opens the connection to Pakt itself. Pakt never
connects into the company network and knows no credentials for the directory, file servers or Exchange. On every run the
agent reports a snapshot and, if permitted, carries out approved changes. Its parameters and messages are in German.

## Setup

1. In Pakt: **Administration → Connectors → Create agent**, leave "enrol with one-time code" ticked. Pakt shows a **one-time
   code** (valid for 24 hours) and **Download installation package**. Only allow the agent to carry out approved changes once
   reading has worked cleanly for a while.
2. Unpack the package on a Windows server in the network, adjust `agent.json` (domain, file servers …) and run as
   administrator:

   ```powershell
   Unblock-File .\*.ps1
   .\pakt-agent-install.ps1 -Code XXXX-XXXX-XXXX-XXXX -Konto COMPANY\gmsa-pakt$
   ```

   The script verifies the signature, copies to `C:\ProgramData\Pakt`, restricts NTFS permissions to administrators, SYSTEM
   and the service account, exchanges the code for its own key and creates the scheduled task. The key only comes into
   existence at that moment, is never displayed and stays on this machine. The package contains no secret.

   | Parameter | Meaning |
   |---|---|
   | `-Code` | one-time code from Pakt |
   | `-Konto` | service account of the scheduled task, ideally a gMSA; default SYSTEM |
   | `-Ziel` | target folder, default `C:\ProgramData\Pakt` |
   | `-Minuten` | interval, default 15 |
   | `-OhneAufgabe` | no scheduled task (for trying out, needs no administrator rights) |

3. Permissions of the service account:
   - **Read AD**: normal domain user permissions. To carry out changes: write access to `member` of the managed groups
     (delegated on the groups' OU), and permission to disable accounts on the users' OU for leavers.
   - **File servers**: read permission on the shares (the agent only reads ACLs, it changes none).
   - **Entra ID**: app registration with certificate, application permissions `User.Read.All`,
     `GroupMember.ReadWrite.All` (or `.Read.All` for reading only), `AuditLog.Read.All` for the last sign-in (Entra ID P1).
     Module `Microsoft.Graph`.
   - **Exchange Online**: the same or a separate app with certificate, role "Exchange Recipient Administrator". Module
     `ExchangeOnlineManagement`.
4. The scheduled task runs every 15 minutes. By hand:

   ```
   powershell.exe -NoProfile -ExecutionPolicy RemoteSigned -File C:\ProgramData\Pakt\pakt-agent.ps1 -Config C:\ProgramData\Pakt\agent.json
   ```

   Start with `-NurLesen` (read only) and check under **Reconciliation** whether accounts and groups are correct. Then adopt the
   structure under **Administration → Adopt existing**.

**New server:** use **Issue one-time code** on the agent. The current key stays valid until the code is redeemed; only the
latest code of an agent is valid. Wrong codes are throttled and logged.

**Without a code** (key `rga_…` placed in `agent-token.txt` by hand): untick the box, the key is shown once.

**First installation:** compare `update-key.txt` from the package with the one in the release. Someone who has taken over
the Pakt server could replace the whole package including that key file.

## What the agent reports

| System | Content |
|---|---|
| ad | users (GUID, sAMAccountName, name, mail, employeeID, enabled, lastLogonTimestamp, OU, department, title, manager) and members of the groups matching a pattern (`groups`, e.g. `GG_*`), including nested groups and descriptions |
| entra | users (object ID, UPN, mail, employeeId, enabled, last sign-in) and members of the groups matching a prefix |
| files | ACL entries of the folders under `paths` down to `depth` levels, classified as group, user, "Everyone" and similarly broad groups, orphaned SID, built-in |
| exchange | full access, "send as" and "send on behalf" of the mailboxes under `mailboxes` (empty: all shared mailboxes) |

Pakt assigns accounts to people: by hand (Reconciliation → Accounts), otherwise by personnel number (`employeeID`), otherwise by email
address.

## What the agent carries out

Only IT tasks for target systems set to automatic (agent) under **Connectors → IT tasks per target system**, and only for
permissions with a technical target in the permission catalogue:

| Target system | Target in the catalogue | Action |
|---|---|---|
| Active Directory | group (sAMAccountName) | `Add-ADGroupMember` / `Remove-ADGroupMember` |
| File server | AD group that grants the folder | as AD (AGDLP), ACLs stay unchanged |
| Entra ID | display name of the group | `New-MgGroupMember` / `Remove-MgGroupMemberByRef` |
| Exchange | `mailbox@domain:FullAccess`, `:SendAs` or `:SendOnBehalf` | `Add-MailboxPermission`, `Add-RecipientPermission`, `Set-Mailbox -GrantSendOnBehalfTo` |
| Leaver | – | `Disable-ADAccount` |

**Limits of the agent.** Before it changes anything, the agent checks every task against its own
configuration. Even a compromised Pakt server or a wrong target in the catalog can only change what is
allowed inside the company network:

| Check | Rule |
|---|---|
| AD and file server groups | only groups matching `ad.writeGroups` (if missing: `ad.groups`), never groups with `adminCount=1` or built-in and privileged groups (Domain, Enterprise, Schema Admins, domain controllers, Group Policy Creator Owners, `S-1-5-32-…` such as Administrators, Account, Backup and Server Operators) |
| AD accounts | only accounts below `ad.searchBase`, never accounts with `adminCount=1`, the built-in Administrator or `krbtgt` |
| Entra groups | only groups with a prefix from `entra.writeGroupPrefixes` (if missing: `entra.groupPrefixes`), never role-assignable groups (`isAssignableToRole`) |
| Mailboxes | only mailboxes listed in `exchange.mailboxes`; if the list is empty, only shared mailboxes |
| Disabling on exit | at most `maxDisablePerRun` accounts per run (default 10); the agent defers the rest without a result and Pakt offers them again after 30 minutes |

Refused tasks show up under **IT tasks** as "failed" with the reason. Without patterns the agent changes no
groups at all. Additionally, the rights of the service account (gMSA) should only reach the groups in these
patterns (delegation on the OU of the permission groups instead of Domain Admin).

Every result goes back to Pakt; only then does a permission count as in effect. Failures appear under **IT tasks** and can
be retried there.

## Self-update

On every run the agent asks Pakt for a newer version (`GET /api/agent/update`). It downloads it, verifies checksum and
**signature** (ECDSA P-256) against the public key `updateKey` from its own configuration, saves itself as
`pakt-agent.ps1.bak`, replaces itself and uses the new version on the next run. If the signature does not match, nothing
changes and Pakt shows the reason.

- `updateKey` is the content of `tools/agent/update-key.txt`; the installation script sets it. Without it the agent does not
  update itself and only reports that a new version is available.
- The agent is signed when a release is built (`tools/agent-sign.sh`). The private key stays with the publisher, not on the
  Pakt server: even someone who takes over the server cannot bring a modified agent into the company network.
- Pakt verifies the signature as well and only offers validly signed packages; outdated agents show up in the health
  check and under Connectors.
- Switch off for one run: `-KeinUpdate`. The account of the scheduled task needs write access to the script's folder.

## Trying it without AD

```powershell
.\tools\agent\pakt-agent.ps1 -Config .\agent.json -Simulation .\simulation.json
```

The simulation reads the systems from a JSON file in the snapshot format and writes completed tasks back to it. The API test
uses exactly this path.
