//! Standard package: common Microsoft licences, portals, remote access, equipment questions and checklist items
//! that an admin adopts by ticking a box as ordinary entries (Administration → rights catalogue, checklists,
//! setup). Identifiers follow Microsoft's list "Product names and service plan identifiers for licensing";
//! for the EU, the "EEA (no Teams)" packages and Microsoft Teams EEA.

use model::dto::{RightKind, Risk, System};

/// A catalogue entry from the package. Target, cost, owner and maximum duration stay empty.
pub struct Right {
    pub key: &'static str,
    pub title: &'static str,
    pub tech: &'static str,
    pub level: &'static str,
    pub risk: Risk,
    pub description: &'static str,
}

/// A checklist template from the package; `ask_manager` = question to the manager on joining.
pub struct Template {
    pub key: &'static str,
    pub kind: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub days: i32,
    pub ask_manager: bool,
}

pub enum Items {
    Rights { section: &'static str, system: System, kind: RightKind, items: &'static [Right] },
    Templates(&'static [Template]),
}

pub struct Group {
    pub key: &'static str,
    pub title: &'static str,
    pub hint: &'static str,
    pub items: Items,
}

pub enum Entry {
    Right(&'static Right),
    Template(&'static Template),
}

/// Looks up an entry by its key.
pub fn find(key: &str) -> Option<(&'static Group, Entry)> {
    GROUPS.iter().find_map(|g| match &g.items {
        Items::Rights { items, .. } => items.iter().find(|r| r.key == key).map(|r| (g, Entry::Right(r))),
        Items::Templates(items) => items.iter().find(|t| t.key == key).map(|t| (g, Entry::Template(t))),
    })
}

pub const GROUPS: &[Group] = &[
    Group {
        key: "m365-business",
        title: "Microsoft 365 Business (bis 300 Personen)",
        hint: "Für Firmen bis 300 Personen.",
        items: Items::Rights {
            section: "Microsoft 365 Business",
            system: System::Entra,
            kind: RightKind::License,
            items: &[
                Right {
                    key: "m365-bb",
                    title: "Microsoft 365 Business Basic",
                    tech: "O365_BUSINESS_ESSENTIALS",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Office im Browser und mobil, Exchange-Postfach, Teams, SharePoint und OneDrive; für Firmen bis 300 Personen.",
                },
                Right {
                    key: "m365-bs",
                    title: "Microsoft 365 Business Standard",
                    tech: "O365_BUSINESS_PREMIUM",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Business Basic, dazu die Office-Desktop-Apps (Word, Excel, Outlook, PowerPoint).",
                },
                Right {
                    key: "m365-bp",
                    title: "Microsoft 365 Business Premium",
                    tech: "SPB",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Business Standard, dazu Intune, Entra ID P1 und Defender for Business für Geräte- und Kontoschutz.",
                },
                Right {
                    key: "m365-apps-business",
                    title: "Microsoft 365 Apps for business",
                    tech: "O365_BUSINESS",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Nur die Office-Apps und OneDrive, ohne Postfach und Teams.",
                },
            ],
        },
    },
    Group {
        key: "m365-enterprise",
        title: "Microsoft 365 Enterprise",
        hint: "Ohne Obergrenze; die EEA-Pakete ohne Teams brauchen zusätzlich Microsoft Teams EEA.",
        items: Items::Rights {
            section: "Microsoft 365 Enterprise",
            system: System::Entra,
            kind: RightKind::License,
            items: &[
                Right {
                    key: "m365-e3",
                    title: "Microsoft 365 E3",
                    tech: "SPE_E3",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Office, Exchange, Teams, SharePoint, Intune, Entra ID P1 und Windows Enterprise; ohne Obergrenze bei der Anzahl.",
                },
                Right {
                    key: "m365-e5",
                    title: "Microsoft 365 E5",
                    tech: "SPE_E5",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie E3, dazu Defender, Entra ID P2, Purview, Power BI Pro und Teams Phone.",
                },
                Right {
                    key: "m365-e7",
                    title: "Microsoft 365 E7",
                    tech: "MICROSOFT_365_E7",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie E5, dazu Microsoft 365 Copilot und die Entra Suite.",
                },
                Right {
                    key: "m365-e3-eea",
                    title: "Microsoft 365 E3 EEA (ohne Teams)",
                    tech: "O365_w/o Teams Bundle_M3",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Microsoft 365 E3, aber ohne Teams; Teams separat über Microsoft Teams EEA.",
                },
                Right {
                    key: "m365-e5-eea",
                    title: "Microsoft 365 E5 EEA (ohne Teams)",
                    tech: "O365_w/o_Teams_Bundle_M5",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Microsoft 365 E5, aber ohne Teams; Teams separat über Microsoft Teams EEA.",
                },
                Right {
                    key: "o365-e1",
                    title: "Office 365 E1",
                    tech: "STANDARDPACK",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Office im Browser und mobil, Exchange, Teams und SharePoint; ohne Desktop-Apps.",
                },
                Right {
                    key: "o365-e3",
                    title: "Office 365 E3",
                    tech: "ENTERPRISEPACK",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Office-Desktop-Apps, Exchange, Teams und SharePoint; ohne Intune und Windows.",
                },
                Right {
                    key: "o365-e5",
                    title: "Office 365 E5",
                    tech: "ENTERPRISEPREMIUM",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Office 365 E3, dazu Defender for Office 365, Purview, Power BI Pro und Teams Phone.",
                },
                Right {
                    key: "m365-apps-enterprise",
                    title: "Microsoft 365 Apps for enterprise",
                    tech: "OFFICESUBSCRIPTION",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Nur die Office-Apps und OneDrive für große Firmen, ohne Postfach und Teams.",
                },
            ],
        },
    },
    Group {
        key: "frontline",
        title: "Frontline (Schicht, Produktion, Filiale)",
        hint: "Für Beschäftigte ohne eigenen PC.",
        items: Items::Rights {
            section: "Frontline",
            system: System::Entra,
            kind: RightKind::License,
            items: &[
                Right {
                    key: "m365-f1",
                    title: "Microsoft 365 F1",
                    tech: "M365_F1",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Teams, SharePoint und OneDrive für Beschäftigte ohne eigenen PC; ohne Postfach.",
                },
                Right {
                    key: "m365-f3",
                    title: "Microsoft 365 F3",
                    tech: "SPE_F1",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Office im Browser und mobil, kleines Postfach (2 GB), Teams und Intune für Beschäftigte ohne eigenen PC.",
                },
                Right {
                    key: "o365-f3",
                    title: "Office 365 F3",
                    tech: "DESKLESSPACK",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Office im Browser und mobil, kleines Postfach und Teams; ohne Intune und Windows.",
                },
            ],
        },
    },
    Group {
        key: "addons",
        title: "Zusatzlizenzen",
        hint: "Zusätze zu einem Paket: Teams, Copilot, Exchange, Visio, Planner und Project, Power Platform.",
        items: Items::Rights {
            section: "Zusatzlizenzen",
            system: System::Entra,
            kind: RightKind::License,
            items: &[
                Right {
                    key: "copilot",
                    title: "Microsoft 365 Copilot",
                    tech: "Microsoft_365_Copilot",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "KI-Assistent in Word, Excel, Outlook, Teams; Zusatz zu einem Microsoft-365-Paket. Copilot sieht alles, was die Person sehen darf.",
                },
                Right {
                    key: "teams-eea",
                    title: "Microsoft Teams EEA",
                    tech: "Microsoft_Teams_EEA_New",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Teams zu den Paketen ohne Teams in der EU.",
                },
                Right {
                    key: "teams-enterprise",
                    title: "Microsoft Teams Enterprise",
                    tech: "Microsoft_Teams_Enterprise_New",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Teams zu den Paketen ohne Teams außerhalb der EU.",
                },
                Right {
                    key: "teams-essentials",
                    title: "Microsoft Teams Essentials",
                    tech: "TEAMS_ESSENTIALS_AAD",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Teams allein, ohne Office-Paket; für kleine Firmen.",
                },
                Right {
                    key: "teams-premium",
                    title: "Microsoft Teams Premium",
                    tech: "M365_TEAMS_PREMIUM",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Erweiterte Besprechungen, Webinare und Schutz vertraulicher Besprechungen; Zusatz zu Teams.",
                },
                Right {
                    key: "teams-phone",
                    title: "Microsoft Teams Phone Standard",
                    tech: "MCOEV",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Telefonieren mit Rufnummer über Teams; dazu braucht es einen Telefonietarif.",
                },
                Right {
                    key: "teams-rooms",
                    title: "Microsoft Teams Rooms Pro",
                    tech: "Microsoft_Teams_Rooms_Pro",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Für Besprechungsräume mit Teams-Geräten, nicht für Personen.",
                },
                Right {
                    key: "exo-p1",
                    title: "Exchange Online (Plan 1)",
                    tech: "EXCHANGESTANDARD",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Postfach mit 50 GB, Kalender und Kontakte, ohne Office-Apps.",
                },
                Right {
                    key: "exo-p2",
                    title: "Exchange Online (Plan 2)",
                    tech: "EXCHANGEENTERPRISE",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Postfach mit 100 GB, unbegrenztem Archiv und Aufbewahrung, ohne Office-Apps.",
                },
                Right {
                    key: "exo-kiosk",
                    title: "Exchange Online Kiosk",
                    tech: "EXCHANGEDESKLESS",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Kleines Postfach (2 GB) im Browser für Beschäftigte ohne eigenen PC.",
                },
                Right {
                    key: "visio-p1",
                    title: "Visio Plan 1",
                    tech: "VISIOONLINE_PLAN1",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Diagramme und Prozesse im Browser.",
                },
                Right {
                    key: "visio-p2",
                    title: "Visio Plan 2",
                    tech: "VISIOCLIENT",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Diagramme und Prozesse mit der Visio-Desktop-App.",
                },
                Right {
                    key: "planner-p1",
                    title: "Planner Plan 1",
                    tech: "PROJECT_P1",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Planung von Aufgaben und einfachen Projekten im Browser.",
                },
                Right {
                    key: "project-p3",
                    title: "Planner and Project Plan 3",
                    tech: "PROJECTPROFESSIONAL",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Projektplanung mit Ressourcen und der Project-Desktop-App.",
                },
                Right {
                    key: "project-p5",
                    title: "Planner and Project Plan 5",
                    tech: "PROJECTPREMIUM",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Plan 3, dazu Portfolio- und Bedarfsplanung über mehrere Projekte.",
                },
                Right {
                    key: "pbi-pro",
                    title: "Power BI Pro",
                    tech: "POWER_BI_PRO",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Berichte und Dashboards erstellen und teilen.",
                },
                Right {
                    key: "pbi-ppu",
                    title: "Power BI Premium Per User",
                    tech: "PBI_PREMIUM_PER_USER",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Power BI Pro, dazu große Datenmengen und häufigere Aktualisierung.",
                },
                Right {
                    key: "powerapps",
                    title: "Power Apps Premium",
                    tech: "POWERAPPS_PER_USER",
                    level: "Lizenz",
                    risk: Risk::Medium,
                    description: "Eigene Apps bauen und nutzen, auch mit Premium-Connectoren zu anderen Systemen.",
                },
                Right {
                    key: "powerautomate",
                    title: "Power Automate Premium",
                    tech: "POWERAUTOMATE_ATTENDED_RPA",
                    level: "Lizenz",
                    risk: Risk::Medium,
                    description: "Abläufe automatisieren, auch mit Premium-Connectoren und Desktop-Automatisierung.",
                },
                Right {
                    key: "w365",
                    title: "Windows 365 Business (Cloud-PC)",
                    tech: "CPC_B_2C_8RAM_128GB",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Windows-PC aus der Cloud; die Kennung steht für 2 vCPU, 8 GB, 128 GB, beim Anlegen an eure Größe anpassen.",
                },
            ],
        },
    },
    Group {
        key: "security",
        title: "Sicherheit und Verwaltung",
        hint: "Einzeln, wenn sie nicht schon im Paket enthalten sind.",
        items: Items::Rights {
            section: "Sicherheit und Verwaltung",
            system: System::Entra,
            kind: RightKind::License,
            items: &[
                Right {
                    key: "entra-p1",
                    title: "Microsoft Entra ID P1",
                    tech: "AAD_PREMIUM",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Bedingter Zugriff, Gruppen nach Regeln und Self-Service fürs Passwort; in Business Premium und E3 enthalten.",
                },
                Right {
                    key: "entra-p2",
                    title: "Microsoft Entra ID P2",
                    tech: "AAD_PREMIUM_P2",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie P1, dazu Privileged Identity Management und Risikoerkennung; in E5 enthalten.",
                },
                Right {
                    key: "intune",
                    title: "Microsoft Intune Plan 1",
                    tech: "INTUNE_A",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Geräte und Apps verwalten (Windows, macOS, iOS, Android); in Business Premium und E3 enthalten.",
                },
                Right {
                    key: "mde-p1",
                    title: "Microsoft Defender for Endpoint P1",
                    tech: "DEFENDER_ENDPOINT_P1",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Virenschutz und Angriffsflächenreduzierung für Geräte; in E3 enthalten.",
                },
                Right {
                    key: "mde-p2",
                    title: "Microsoft Defender for Endpoint P2",
                    tech: "WIN_DEF_ATP",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie P1, dazu Erkennung und Reaktion (EDR) und Bedrohungssuche; in E5 enthalten.",
                },
                Right {
                    key: "mdo-p1",
                    title: "Microsoft Defender for Office 365 (Plan 1)",
                    tech: "ATP_ENTERPRISE",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Schutz vor Phishing und schädlichen Anhängen und Links in Mail und Teams.",
                },
                Right {
                    key: "mdo-p2",
                    title: "Microsoft Defender for Office 365 (Plan 2)",
                    tech: "THREAT_INTELLIGENCE",
                    level: "Lizenz",
                    risk: Risk::Low,
                    description: "Wie Plan 1, dazu Angriffssimulation und Untersuchung; in E5 enthalten.",
                },
            ],
        },
    },
    Group {
        key: "apps",
        title: "Portale und Anwendungen",
        hint: "Allgemein benannt; nach dem Übernehmen an eure Systeme anpassen.",
        items: Items::Rights {
            section: "Portale und Anwendungen",
            system: System::Manual,
            kind: RightKind::App,
            items: &[
                Right {
                    key: "intranet",
                    title: "Intranet (SharePoint)",
                    tech: "INTRANET",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Interne Startseite mit Neuigkeiten und Dokumenten; Titel an euer Intranet anpassen.",
                },
                Right {
                    key: "erp",
                    title: "ERP",
                    tech: "ERP",
                    level: "Benutzer",
                    risk: Risk::Medium,
                    description: "Warenwirtschaft und Auftragsabwicklung, z. B. SAP, Microsoft Dynamics 365, proALPHA; Titel an euer System anpassen.",
                },
                Right {
                    key: "crm",
                    title: "CRM",
                    tech: "CRM",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Kunden, Kontakte und Verkaufschancen, z. B. Salesforce, HubSpot, Dynamics 365 Sales; Titel an euer System anpassen.",
                },
                Right {
                    key: "finance",
                    title: "Buchhaltung und Finanzen",
                    tech: "FIBU",
                    level: "Benutzer",
                    risk: Risk::Medium,
                    description: "Finanzbuchhaltung und Zahlungen, z. B. DATEV, Lexware; Titel an euer System anpassen.",
                },
                Right {
                    key: "hr",
                    title: "Personalportal",
                    tech: "HR",
                    level: "Benutzer",
                    risk: Risk::Medium,
                    description: "Personaldaten, Urlaub und Gehaltsabrechnung, z. B. Personio, SAP SuccessFactors; enthält personenbezogene Daten.",
                },
                Right {
                    key: "time",
                    title: "Zeiterfassung",
                    tech: "ZEIT",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Arbeitszeiten erfassen und auswerten.",
                },
                Right {
                    key: "travel",
                    title: "Reisekosten",
                    tech: "REISE",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Dienstreisen und Spesen abrechnen.",
                },
                Right {
                    key: "servicedesk",
                    title: "Service-Desk (Ticketsystem)",
                    tech: "TICKET",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Anfragen an IT und andere Abteilungen, z. B. Jira Service Management, Zammad, ServiceNow.",
                },
                Right {
                    key: "dms",
                    title: "Dokumentenmanagement",
                    tech: "DMS",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Verträge, Rechnungen und Akten revisionssicher ablegen, z. B. d.velop, ELO, DocuWare.",
                },
                Right {
                    key: "pm",
                    title: "Projektmanagement",
                    tech: "PM",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Projekte und Aufgaben im Team, z. B. Jira, Asana, monday.com.",
                },
                Right {
                    key: "acrobat",
                    title: "Adobe Acrobat Pro",
                    tech: "ACROBAT",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "PDFs bearbeiten, umwandeln und signieren.",
                },
                Right {
                    key: "creative",
                    title: "Adobe Creative Cloud",
                    tech: "CREATIVE_CLOUD",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Photoshop, Illustrator, InDesign und weitere Gestaltungsprogramme.",
                },
                Right {
                    key: "print",
                    title: "Drucken (Follow-me)",
                    tech: "DRUCK",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Drucken an jedem Gerät der Firma, freigegeben mit Karte oder PIN.",
                },
                Right {
                    key: "wlan",
                    title: "WLAN für Mitarbeitende",
                    tech: "WLAN",
                    level: "Benutzer",
                    risk: Risk::Low,
                    description: "Zugang zum Firmen-WLAN mit dem eigenen Konto oder Zertifikat.",
                },
            ],
        },
    },
    Group {
        key: "remote",
        title: "Fernzugriff",
        hint: "Zugang von außen ins Firmennetz.",
        items: Items::Rights {
            section: "Fernzugriff",
            system: System::Manual,
            kind: RightKind::Remote,
            items: &[
                Right {
                    key: "vpn",
                    title: "VPN",
                    tech: "VPN",
                    level: "Benutzer",
                    risk: Risk::Medium,
                    description: "Sicherer Zugang ins Firmennetz von unterwegs und aus dem Homeoffice.",
                },
                Right {
                    key: "rds",
                    title: "Remote-Desktop (Terminalserver)",
                    tech: "RDS",
                    level: "Benutzer",
                    risk: Risk::Medium,
                    description: "Anmeldung an einem Terminalserver oder virtuellen Desktop, z. B. Citrix, Azure Virtual Desktop.",
                },
            ],
        },
    },
    Group {
        key: "equipment",
        title: "Ausstattung (Frage an die Führungskraft)",
        hint: "Die Führungskraft kreuzt beim Eintritt an, was nötig ist.",
        items: Items::Templates(&[
            Template {
                key: "laptop",
                kind: "join",
                title: "Laptop nötig?",
                hint: "Gerät einrichten und am ersten Tag übergeben",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "desktop",
                kind: "join",
                title: "Desktop-PC nötig?",
                hint: "Gerät einrichten und am Arbeitsplatz aufbauen",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "monitor",
                kind: "join",
                title: "Monitor nötig?",
                hint: "Am Arbeitsplatz aufbauen",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "dock",
                kind: "join",
                title: "Dockingstation nötig?",
                hint: "Am Arbeitsplatz aufbauen",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "headset",
                kind: "join",
                title: "Headset nötig?",
                hint: "Für Telefonate und Besprechungen bereitlegen",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "phone",
                kind: "join",
                title: "Diensthandy nötig?",
                hint: "Gerät mit Vertrag einrichten",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "tablet",
                kind: "join",
                title: "Tablet nötig?",
                hint: "Gerät einrichten und übergeben",
                days: -3,
                ask_manager: true,
            },
            Template {
                key: "card",
                kind: "join",
                title: "Zutrittskarte nötig?",
                hint: "Karte am ersten Tag übergeben, unter Ausstattung eintragen",
                days: 0,
                ask_manager: true,
            },
            Template {
                key: "key",
                kind: "join",
                title: "Schlüssel nötig?",
                hint: "Schlüssel am ersten Tag übergeben, unter Ausstattung eintragen",
                days: 0,
                ask_manager: true,
            },
            Template {
                key: "car",
                kind: "join",
                title: "Firmenwagen nötig?",
                hint: "Fahrzeug bestellen bzw. zuteilen, Übergabeprotokoll vorbereiten",
                days: -14,
                ask_manager: true,
            },
            Template {
                key: "fuel",
                kind: "join",
                title: "Tankkarte nötig?",
                hint: "Karte bestellen und übergeben",
                days: -7,
                ask_manager: true,
            },
            Template {
                key: "parking",
                kind: "join",
                title: "Parkplatz nötig?",
                hint: "Stellplatz zuteilen",
                days: -7,
                ask_manager: true,
            },
            Template {
                key: "bizcards",
                kind: "join",
                title: "Visitenkarten nötig?",
                hint: "Mit Name, Funktion und Kontaktdaten bestellen",
                days: -7,
                ask_manager: true,
            },
        ]),
    },
    Group {
        key: "checklist",
        title: "Checklistenpunkte bei Ein- und Austritt",
        hint: "Entstehen bei jedem Ein- bzw. Austritt für die zuständige Gruppe.",
        items: Items::Templates(&[
            Template {
                key: "join-account",
                kind: "join",
                title: "Konto und Postfach anlegen",
                hint: "Anmeldekonto und Postfach vor dem ersten Tag bereitstellen",
                days: -3,
                ask_manager: false,
            },
            Template {
                key: "join-desk",
                kind: "join",
                title: "Arbeitsplatz vorbereiten",
                hint: "Platz, Möbel und Zubehör",
                days: -1,
                ask_manager: false,
            },
            Template {
                key: "join-plan",
                kind: "join",
                title: "Einarbeitungsplan besprechen",
                hint: "Erste Woche, Ansprechpersonen, Ziele",
                days: 0,
                ask_manager: false,
            },
            Template {
                key: "join-safety",
                kind: "join",
                title: "Sicherheitsunterweisung",
                hint: "Datenschutz und Informationssicherheit, Teilnahme bestätigen",
                days: 5,
                ask_manager: false,
            },
            Template {
                key: "leave-talk",
                kind: "leave",
                title: "Abschlussgespräch",
                hint: "Übergabe der Aufgaben klären",
                days: -5,
                ask_manager: false,
            },
            Template {
                key: "leave-data",
                kind: "leave",
                title: "Daten sichern und übergeben",
                hint: "Dateien und Postfach an die Nachfolge übergeben",
                days: -2,
                ask_manager: false,
            },
            Template {
                key: "leave-forward",
                kind: "leave",
                title: "Postfach-Weiterleitung einrichten",
                hint: "Abwesenheitsnotiz und Weiterleitung für 3 Monate",
                days: 0,
                ask_manager: false,
            },
            Template {
                key: "leave-lock",
                kind: "leave",
                title: "Konto sperren",
                hint: "Anmeldekonto am letzten Arbeitstag sperren",
                days: 0,
                ask_manager: false,
            },
        ]),
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use model::dto::{RightKind, System};
    use std::collections::HashSet;

    fn rights() -> Vec<(&'static Group, &'static Right)> {
        GROUPS
            .iter()
            .flat_map(|g| match &g.items {
                Items::Rights { items, .. } => items.iter().map(|r| (g, r)).collect::<Vec<_>>(),
                Items::Templates(_) => Vec::new(),
            })
            .collect()
    }

    fn templates() -> Vec<&'static Template> {
        GROUPS
            .iter()
            .flat_map(|g| match &g.items {
                Items::Templates(items) => items.iter().collect::<Vec<_>>(),
                Items::Rights { .. } => Vec::new(),
            })
            .collect()
    }

    #[test]
    fn keys_unique() {
        let mut seen = HashSet::new();
        for g in GROUPS {
            assert!(seen.insert(g.key), "duplicate group: {}", g.key);
        }
        for (_, r) in rights() {
            assert!(seen.insert(r.key), "duplicate key: {}", r.key);
        }
        for t in templates() {
            assert!(seen.insert(t.key), "duplicate key: {}", t.key);
        }
    }

    #[test]
    fn titles_unique() {
        let mut seen = HashSet::new();
        for (_, r) in rights() {
            assert!(seen.insert(r.title.to_lowercase()), "duplicate title: {}", r.title);
        }
        let mut seen = HashSet::new();
        for t in templates() {
            assert!(seen.insert((t.kind, t.title.to_lowercase())), "duplicate template: {}", t.title);
        }
    }

    #[test]
    fn tech_unique_per_system() {
        let mut seen = HashSet::new();
        for g in GROUPS {
            if let Items::Rights { system, items, .. } = &g.items {
                for r in *items {
                    assert!(seen.insert((system.slug(), r.tech.to_lowercase())), "duplicate identifier: {}", r.tech);
                }
            }
        }
    }

    #[test]
    fn fields_within_limits() {
        let len = |s: &str| s.chars().count();
        for g in GROUPS {
            assert!(!g.title.is_empty() && !g.hint.is_empty(), "{}", g.key);
            if let Items::Rights { section, items, .. } = &g.items {
                assert!((2..=60).contains(&len(section)), "{section}");
                for r in *items {
                    assert!((2..=120).contains(&len(r.title)), "{}", r.title);
                    assert!((1..=200).contains(&len(r.tech)), "{}", r.title);
                    assert!((1..=40).contains(&len(r.level)), "{}", r.title);
                    assert!((1..=500).contains(&len(r.description)), "{}", r.title);
                }
            }
        }
        for t in templates() {
            assert!((2..=120).contains(&len(t.title)), "{}", t.title);
            assert!(len(t.hint) <= 300, "{}", t.title);
            assert!((-90..=90).contains(&t.days), "{}", t.title);
            assert!(matches!(t.kind, "join" | "leave"), "{}", t.title);
        }
    }

    #[test]
    fn questions_are_questions() {
        for t in templates() {
            if t.ask_manager {
                assert!(t.kind == "join" && t.title.ends_with('?'), "{}", t.title);
            } else {
                assert!(!t.title.ends_with('?'), "{}", t.title);
            }
        }
    }

    #[test]
    fn licenses_are_entra() {
        for g in GROUPS {
            if let Items::Rights { system, kind: RightKind::License, .. } = &g.items {
                assert_eq!(*system, System::Entra, "{}", g.key);
            }
        }
    }

    #[test]
    fn find_works() {
        match find("m365-e3") {
            Some((g, Entry::Right(r))) => {
                assert_eq!(r.tech, "SPE_E3");
                assert_eq!(g.key, "m365-enterprise");
            }
            _ => panic!("m365-e3 missing"),
        }
        match find("laptop") {
            Some((_, Entry::Template(t))) => assert!(t.ask_manager && t.title == "Laptop nötig?"),
            _ => panic!("laptop missing"),
        }
        assert!(find("quatsch").is_none());
    }

    #[test]
    fn counts() {
        assert_eq!(GROUPS.len(), 9);
        assert_eq!(rights().len(), 59);
        assert_eq!(templates().len(), 21);
    }
}
