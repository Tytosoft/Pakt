# Retention and deletion concept

[Deutsche Version](de/retention.md)

As of 20 November 2026. Applies to the data Pakt itself stores (PostgreSQL and data folder). The periods are under
**Reports → Data protection** and administrators can change them there. The hourly maintenance applies them (with the
database owner role, not the operating role).

## Purpose and legal basis

Pakt manages access permissions: who requests what, who approves, who fulfils, who reviews regularly. Legal bases are the
employment relationship (Section 26 BDSG and Art. 88 GDPR, Art. 6(1)(b) GDPR), the duty to secure processing (Art. 32 GDPR)
and accountability (Art. 5(2) GDPR, ISO 27001, NIS2).

## Data and periods

| Data | Content | Period | How it is deleted |
|---|---|---|---|
| Master data of people | name, email, personnel number, cost centre, location, contract type, line manager, sponsor | **24 months after exit** (adjustable 6 to 120) | anonymised: placeholder such as "Gelöschte Person 12"; area, department and dates stay for statistics and the audit log |
| Permissions and roles | target and effect per person | revoked on exit | deleted; what remains is attached to the anonymised placeholder |
| Requests, questions, decisions | reasons, comments, grounds for rejection | with the person | free text replaced by "(gelöscht)" |
| Recertifications | decisions and notes | with the person | notes emptied |
| IT tasks | name, identifiers, accounts, notes | with the person | name replaced, identifiers and notes emptied |
| Accounts in Pakt | user name, display name, email, sign-in methods | locked on exit, anonymised with the person | renamed, locked; sessions, passkeys, recovery codes, deputies deleted |
| Snapshots from target systems | accounts, groups, folder and mailbox permissions | until the next delivery (usually 15 minutes) | each delivery replaces the previous one |
| Notifications | subject, text, link | **12 months** (adjustable 1 to 60) | deleted |
| Audit log | who, when, what (with names) | **120 months** (adjustable 12 to 240) | whole months deleted, see below |
| Sessions, failed attempts, sign-in processes | token hash, address, browser | 1 day | deleted |

## Audit log and hash chain

The audit log is append-only; every entry carries the hash of its predecessor. It contains names because it must prove who
did what. It is therefore kept longer than master data and is not anonymised (evidence purpose, Art. 17(3)(b) and (e) GDPR). After the period
the maintenance deletes whole months. An anchor keeps number and hash of the last deleted entry so that the chain stays
verifiable from there. Anonymisation itself is logged without names ("person #12 anonymised after 24 months").

## Access reports (Art. 15 GDPR)

Under **Reports → Data protection** or on a person's page Pakt creates a report as JSON: master data, permissions, roles,
requests with questions, recertifications, IT tasks, accounts in the target systems and in Pakt, and the audit
entries that mention the name. Administrators, people with *Manage* in the area and people with the additional level *Data
protection* may create it. Every report is logged.

## Backups

Database backups contain older states. Keep them for at most 30 days so that deleted data does not exist longer than
necessary. After a restore the maintenance runs at start and applies the periods again.
