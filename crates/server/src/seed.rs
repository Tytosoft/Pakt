//! Initial setup. Without accounts, the setup wizard waits with a one-time code. With
//! `PAKT_ADMIN_BOOTSTRAP=1` an administrator with a random password is created instead; with
//! `PAKT_DEMO=1` sample data as well: a holding with two subsidiaries, account groups
//! with and without mandatory 2FA, accounts with different levels, roles with rules, persons, rights,
//! requests, segregation of duties and a running recertification.
//! The logins appear once in the log and in `initial-credentials.txt` in the data directory.

use std::collections::HashMap;
use std::io::Write;

use sqlx::{PgConnection, PgPool};

use crate::crypto::{hash_password, random_password, random_token, sha256_hex};
use crate::db::scoped;
use crate::routes::agent;
use crate::state::AppState;
use crate::{audit, rights};

type BoxError = Box<dyn std::error::Error>;

pub async fn bootstrap(st: &AppState, owner: &PgPool) -> Result<(), BoxError> {
    let accounts: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM accounts").fetch_one(&st.pool).await?;
    if accounts > 0 {
        return Ok(());
    }
    if !st.config.demo && !st.config.bootstrap_admin {
        return offer_setup(st).await;
    }
    let mut lines = vec![
        "Credentials for the first start. Delete this file after noting them down.".to_string(),
        "Accounts in groups that require 2FA set up the authenticator app at their first sign-in; everyone else can do so voluntarily under My account.".to_string(),
        String::new(),
    ];
    let password = random_password();
    let mut conn = st.pool.acquire().await?;
    let admin_id = insert_account(&mut conn, "admin", "Administrator", &password, true).await?;
    drop(conn);
    lines.push(format!("admin            {password}   Administrator, 2FA optional (under My account)"));
    audit::record(st, "System", "konto_angelegt", "Administrator (admin) beim ersten Start").await?;
    if st.config.demo {
        demo(st, admin_id, &mut lines).await?;
        connected(st, owner, admin_id).await?;
        mark_demo(st, admin_id).await?;
    }
    for line in &lines {
        tracing::warn!("{line}");
    }
    write_private(&st.config.data_dir.join("initial-credentials.txt"), &lines.join("\n"))?;
    Ok(())
}

/// New one-time code for the setup wizard; on every start as long as there is no account.
async fn offer_setup(st: &AppState) -> Result<(), BoxError> {
    let code = agent::new_code();
    sqlx::query("UPDATE settings SET value = $1 WHERE key = 'setup_code'")
        .bind(agent::code_hash(&code))
        .execute(&st.pool)
        .await?;
    let file = crate::routes::setup::CODE_FILE;
    write_private(
        &st.config.data_dir.join(file),
        &format!(
            "Setup code: {code}\n\nOpen Pakt at {} and enter the code in the wizard. It is valid until the next start\nand only while no account exists. The file disappears after setup.",
            st.config.base_url
        ),
    )?;
    tracing::warn!(
        "Setup pending: open {} in the browser, setup code {code} (also in {file} in the data directory)",
        st.config.base_url
    );
    Ok(())
}

fn write_private(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(content.as_bytes())?;
    file.write_all(b"\n")
}

async fn insert_account(
    conn: &mut PgConnection,
    username: &str,
    name: &str,
    password: &str,
    admin: bool,
) -> Result<i64, sqlx::Error> {
    let hash = hash_password(password);
    sqlx::query_scalar(
        // The sample company is German, so its accounts start in German.
        "INSERT INTO accounts (username, display_name, password_hash, is_admin, initial_password, language) VALUES ($1, $2, $3, $4, true, 'de') RETURNING id",
    )
    .bind(username)
    .bind(name)
    .bind(hash)
    .bind(admin)
    .fetch_one(conn)
    .await
}

async fn insert_area(conn: &mut PgConnection, parent: Option<i64>, kind: &str, name: &str) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("INSERT INTO areas (parent_id, kind, name) VALUES ($1, $2, $3) RETURNING id")
        .bind(parent)
        .bind(kind)
        .bind(name)
        .fetch_one(conn)
        .await
}

async fn insert_group(conn: &mut PgConnection, name: &str, description: &str, mfa: bool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar("INSERT INTO groups (name, description, mfa_required) VALUES ($1, $2, $3) RETURNING id")
        .bind(name)
        .bind(description)
        .bind(mfa)
        .fetch_one(conn)
        .await
}

async fn add_member(conn: &mut PgConnection, group: i64, account: i64) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO group_members (group_id, account_id) VALUES ($1, $2)")
        .bind(group)
        .bind(account)
        .execute(conn)
        .await?;
    Ok(())
}

async fn grant(
    conn: &mut PgConnection,
    area: i64,
    account: Option<i64>,
    group: Option<i64>,
    level: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO area_grants (area_id, account_id, group_id, level) VALUES ($1, $2, $3, $4)")
        .bind(area)
        .bind(account)
        .bind(group)
        .bind(level)
        .execute(conn)
        .await?;
    Ok(())
}

struct DemoPerson {
    name: &'static str,
    initials: &'static str,
    email: &'static str,
    dept: &'static str,
    function: &'static str,
    /// Join date as a date or as an offset in days from today ("+4").
    entry: &'static str,
    manager: &'static str,
    /// Planned exit in days from today.
    exit_in: Option<i32>,
    status: &'static str,
}

const PEOPLE: [DemoPerson; 14] = [
    DemoPerson {
        name: "Anna Becker",
        initials: "AB",
        email: "a.becker@example.com",
        dept: "Vertrieb",
        function: "Innendienst",
        entry: "2022-04-01",
        manager: "Thomas Krämer",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Jonas Weber",
        initials: "JW",
        email: "j.weber@example.com",
        dept: "Vertrieb",
        function: "Innendienst",
        entry: "+4",
        manager: "Thomas Krämer",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Sara Nowak",
        initials: "SN",
        email: "s.nowak@example.com",
        dept: "Buchhaltung",
        function: "Kreditoren",
        entry: "+5",
        manager: "Claudia Graf",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Lea Hoffmann",
        initials: "LH",
        email: "l.hoffmann@example.com",
        dept: "Marketing",
        function: "Content",
        entry: "2019-02-01",
        manager: "Petra Lang",
        exit_in: Some(6),
        status: "active",
    },
    DemoPerson {
        name: "Markus Schulz",
        initials: "MS",
        email: "m.schulz@example.com",
        dept: "Einkauf",
        function: "Disposition",
        entry: "2016-08-15",
        manager: "Jan Roth",
        exit_in: None,
        status: "moving",
    },
    DemoPerson {
        name: "Tim Roth",
        initials: "TR",
        email: "t.roth@example.com",
        dept: "Buchhaltung",
        function: "Controlling",
        entry: "2021-09-01",
        manager: "Claudia Graf",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Claudia Graf",
        initials: "CG",
        email: "c.graf@example.com",
        dept: "Buchhaltung",
        function: "Leitung",
        entry: "2012-03-01",
        manager: "Geschäftsführung",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Thomas Krämer",
        initials: "TK",
        email: "t.kraemer@example.com",
        dept: "Vertrieb",
        function: "Leitung",
        entry: "2014-06-01",
        manager: "Geschäftsführung",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Mehmet Fuchs",
        initials: "MF",
        email: "m.fuchs@example.com",
        dept: "IT",
        function: "ERP-Betreuung",
        entry: "2018-10-01",
        manager: "Lars Brandt",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Petra Lang",
        initials: "PL",
        email: "p.lang@example.com",
        dept: "Marketing",
        function: "Leitung",
        entry: "2017-01-01",
        manager: "Geschäftsführung",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Elif Kaya",
        initials: "EK",
        email: "e.kaya@example.com",
        dept: "Vertrieb",
        function: "Außendienst",
        entry: "2023-07-01",
        manager: "Thomas Krämer",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Lars Brandt",
        initials: "LB",
        email: "l.brandt@example.com",
        dept: "IT",
        function: "Leitung",
        entry: "2015-04-01",
        manager: "Geschäftsführung",
        exit_in: None,
        status: "active",
    },
    // Manager without rights in Pakt: sees only "My team" (account j.roth).
    DemoPerson {
        name: "Jan Roth",
        initials: "JR",
        email: "j.roth@example.com",
        dept: "Einkauf",
        function: "Leitung",
        entry: "2013-05-01",
        manager: "Geschäftsführung",
        exit_in: None,
        status: "active",
    },
    DemoPerson {
        name: "Nina Vogel",
        initials: "NV",
        email: "n.vogel@example.com",
        dept: "Einkauf",
        function: "Einkauf operativ",
        entry: "2024-03-01",
        manager: "Jan Roth",
        exit_in: None,
        status: "active",
    },
];

const DEPTS: [&str; 5] = ["Vertrieb", "Buchhaltung", "Marketing", "Einkauf", "IT"];

fn erp_role(dept: &str) -> &'static str {
    match dept {
        "Vertrieb" => "Aufträge erfassen",
        "Buchhaltung" => "Buchungen erfassen",
        "Einkauf" => "Bestellungen anlegen",
        "Marketing" => "Artikeltexte pflegen",
        _ => "Lesezugriff",
    }
}

type Chain = Vec<(String, String)>;

fn step(title: impl Into<String>, detail: impl Into<String>) -> (String, String) {
    (title.into(), detail.into())
}

struct Entry<'a> {
    key: &'a str,
    title: &'a str,
    section: &'a str,
    system: &'a str,
    name: &'a str,
    tech: &'a str,
    level: &'a str,
    risk: &'a str,
    description: &'a str,
    owner: Option<i64>,
    max_days: Option<i32>,
}

async fn insert_catalog(
    conn: &mut PgConnection,
    catalog: &mut HashMap<String, i64>,
    e: Entry<'_>,
) -> Result<(), sqlx::Error> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO catalog (title, section, system, name, tech, level, risk, description, owner_id, max_days)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10) RETURNING id",
    )
    .bind(e.title)
    .bind(e.section)
    .bind(e.system)
    .bind(e.name)
    .bind(e.tech)
    .bind(e.level)
    .bind(e.risk)
    .bind(e.description)
    .bind(e.owner)
    .bind(e.max_days)
    .fetch_one(conn)
    .await?;
    catalog.insert(e.key.to_string(), id);
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn insert_role(
    conn: &mut PgConnection,
    area: i64,
    name: &str,
    description: &str,
    owner: Option<i64>,
    auto: bool,
    dept: Option<&str>,
    function: Option<&str>,
    recertified_days_ago: Option<i32>,
    items: &[i64],
) -> Result<i64, sqlx::Error> {
    let id: i64 = sqlx::query_scalar(
        "INSERT INTO roles (area_id, name, description, owner_id, auto, rule_depts, rule_functions, recertified_at, recertified_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, now() - make_interval(days => $8), CASE WHEN $8 IS NULL THEN '' ELSE 'Beispieldaten' END)
         RETURNING id",
    )
    .bind(area)
    .bind(name)
    .bind(description)
    .bind(owner)
    .bind(auto)
    .bind(dept.map(|d| vec![d.to_string()]).unwrap_or_default())
    .bind(function.map(|f| vec![f.to_string()]).unwrap_or_default())
    .bind(recertified_days_ago)
    .fetch_one(&mut *conn)
    .await?;
    for item in items {
        sqlx::query("INSERT INTO role_items (role_id, catalog_id) VALUES ($1, $2)")
            .bind(id)
            .bind(item)
            .execute(&mut *conn)
            .await?;
    }
    Ok(id)
}

/// Runs in a transaction on behalf of the administrator, because personal data sits behind
/// row-level security.
async fn demo(st: &AppState, admin_id: i64, lines: &mut Vec<String>) -> Result<(), BoxError> {
    let mut tx = scoped(&st.pool, admin_id).await?;

    // Areas: holding with central areas and two subsidiaries.
    let holding = insert_area(&mut tx, None, "company", "Beispiel Holding").await?;
    let vertrieb_gmbh = insert_area(&mut tx, Some(holding), "subsidiary", "Beispiel Vertrieb GmbH").await?;
    let logistik_gmbh = insert_area(&mut tx, Some(holding), "subsidiary", "Beispiel Logistik GmbH").await?;
    let mut dept_area: HashMap<&str, i64> = HashMap::new();
    dept_area.insert("Vertrieb", insert_area(&mut tx, Some(vertrieb_gmbh), "unit", "Vertrieb").await?);
    dept_area.insert("Marketing", insert_area(&mut tx, Some(vertrieb_gmbh), "unit", "Marketing").await?);
    dept_area.insert("Einkauf", insert_area(&mut tx, Some(logistik_gmbh), "unit", "Einkauf").await?);
    dept_area.insert("Buchhaltung", insert_area(&mut tx, Some(holding), "unit", "Buchhaltung").await?);
    dept_area.insert("IT", insert_area(&mut tx, Some(holding), "unit", "IT").await?);

    // Account groups.
    let managers = insert_group(&mut tx, "Führungskräfte", "Genehmigen Anträge in ihren Bereichen", true).await?;
    let keyusers =
        insert_group(&mut tx, "Keyuser Vertrieb GmbH", "Beantragen Rechte für die Vertriebs-GmbH", true).await?;
    let hr = insert_group(&mut tx, "Personalabteilung", "Ein- und Austritte, beantragt in allen Firmen", true).await?;
    let auditors = insert_group(&mut tx, "Prüfer", "Sehen alles, ändern nichts", false).await?;
    let it_ops =
        insert_group(&mut tx, "IT-Betrieb", "Setzt Rechte in AD, Entra ID, Dateiservern und Exchange um", true).await?;
    let erp_ops = insert_group(&mut tx, "ERP-Betreuung", "Setzt Rechte im ERP um", true).await?;
    for (system, group) in
        [("ad", it_ops), ("files", it_ops), ("entra", it_ops), ("exchange", it_ops), ("manual", erp_ops)]
    {
        sqlx::query("UPDATE fulfil_routes SET mode = 'task', group_id = $2 WHERE system = $1")
            .bind(system)
            .bind(group)
            .execute(&mut *tx)
            .await?;
    }
    grant(&mut tx, vertrieb_gmbh, None, Some(keyusers), 2).await?;
    grant(&mut tx, holding, None, Some(hr), 2).await?;
    grant(&mut tx, holding, None, Some(auditors), 1).await?;

    // Accounts. Two managers in sales, so that high-risk requests can get two approvals.
    let demo_accounts: [(&str, &str, i64, Option<(i64, i64)>, &str); 7] = [
        ("m.fuchs", "Mehmet Fuchs", it_ops, None, "Fulfil: IT operations and ERP support, sees no areas"),
        ("t.kraemer", "Thomas Krämer", managers, Some((vertrieb_gmbh, 3)), "Manage: Beispiel Vertrieb GmbH"),
        ("p.lang", "Petra Lang", managers, Some((vertrieb_gmbh, 3)), "Manage: Beispiel Vertrieb GmbH"),
        ("c.graf", "Claudia Graf", managers, Some((dept_area["Buchhaltung"], 3)), "Manage: Buchhaltung"),
        ("e.kaya", "Elif Kaya", keyusers, None, "Request: Beispiel Vertrieb GmbH"),
        ("personal", "Personalabteilung", hr, None, "Request: all companies"),
        ("pruefer", "Prüfung", auditors, None, "View: all companies, no 2FA requirement"),
    ];
    let mut account_ids: HashMap<&str, i64> = HashMap::new();
    for (username, name, group, direct, note) in demo_accounts {
        let password = random_password();
        let id = insert_account(&mut tx, username, name, &password, false).await?;
        add_member(&mut tx, group, id).await?;
        if let Some((area, level)) = direct {
            grant(&mut tx, area, Some(id), None, level).await?;
        }
        account_ids.insert(username, id);
        lines.push(format!("{username:<16} {password}   {note}"));
    }
    add_member(&mut tx, erp_ops, account_ids["m.fuchs"]).await?;
    // Pure manager: no group, no area, only via the "manager" field on persons.
    let password = random_password();
    let roth = insert_account(&mut tx, "j.roth", "Jan Roth", &password, false).await?;
    account_ids.insert("j.roth", roth);
    lines.push(format!("{:<16} {password}   Manager: My team only (Einkauf)", "j.roth"));
    // Data protection: data subject access, retention periods and audit log, without seeing persons and requests.
    let password = random_password();
    let privacy = insert_account(&mut tx, "datenschutz", "Datenschutz", &password, false).await?;
    lines.push(format!(
        "{:<16} {password}   Extra levels data protection and read audit log: all companies",
        "datenschutz"
    ));
    account_ids.insert("datenschutz", privacy);
    for (account, duty) in [(privacy, "privacy"), (privacy, "audit"), (account_ids["pruefer"], "audit")] {
        sqlx::query("INSERT INTO area_duties (area_id, account_id, duty) VALUES ($1, $2, $3)")
            .bind(holding)
            .bind(account)
            .bind(duty)
            .execute(&mut *tx)
            .await?;
    }
    let kraemer = Some(account_ids["t.kraemer"]);
    let graf = Some(account_ids["c.graf"]);
    let lang = Some(account_ids["p.lang"]);

    // Catalogue.
    let mut catalog: HashMap<String, i64> = HashMap::new();
    for dept in DEPTS {
        let owner = match dept {
            "Vertrieb" => kraemer,
            "Buchhaltung" => graf,
            "Marketing" => lang,
            _ => Some(admin_id),
        };
        let folder_key = format!("ordner:{dept}");
        let folder_title = format!("Ordner {dept}, ändern");
        let folder_tech = format!("\\\\fs01\\Daten\\{dept}");
        let folder_desc = format!("Abteilungslaufwerk {dept}");
        insert_catalog(
            &mut tx,
            &mut catalog,
            Entry {
                key: &folder_key,
                title: &folder_title,
                section: "Ordner",
                system: "files",
                name: dept,
                tech: &folder_tech,
                level: "Ändern",
                risk: "medium",
                description: &folder_desc,
                owner,
                max_days: None,
            },
        )
        .await?;
        let team_key = format!("team:{dept}");
        let team = format!("Team {dept}");
        insert_catalog(
            &mut tx,
            &mut catalog,
            Entry {
                key: &team_key,
                title: &team,
                section: "Microsoft 365",
                system: "entra",
                name: &team,
                tech: "über AD synchronisiert",
                level: "Mitglied",
                risk: "low",
                description: "",
                owner,
                max_days: None,
            },
        )
        .await?;
        let erp_key = format!("erp:{dept}");
        let erp = format!("ERP · {}", erp_role(dept));
        insert_catalog(
            &mut tx,
            &mut catalog,
            Entry {
                key: &erp_key,
                title: &erp,
                section: "Anwendungen",
                system: "manual",
                name: &erp,
                tech: "Aufgabe an die ERP-Betreuung",
                level: "Aufgabe",
                risk: "medium",
                description: "",
                owner,
                max_days: None,
            },
        )
        .await?;
    }
    let extra: [Entry; 10] = [
        Entry {
            key: "webshop-admin",
            title: "Webshop, Administrator",
            section: "Anwendungen",
            system: "ad",
            name: "Webshop-Admin",
            tech: "GG_Webshop_Admin",
            level: "Administrator",
            risk: "high",
            description: "Nur stundenweise für Wartung",
            owner: lang,
            max_days: None,
        },
        Entry {
            key: "allgemein",
            title: "Ordner Allgemein, lesen",
            section: "Ordner",
            system: "files",
            name: "Allgemein",
            tech: "\\\\fs01\\Daten\\Allgemein",
            level: "Lesen",
            risk: "low",
            description: "Für alle Mitarbeitenden",
            owner: Some(admin_id),
            max_days: None,
        },
        Entry {
            key: "e3",
            title: "Lizenz Microsoft 365 E3",
            section: "Microsoft 365",
            system: "entra",
            name: "Microsoft 365 E3",
            tech: "LIC_M365_E3",
            level: "Lizenz",
            risk: "low",
            description: "",
            owner: Some(admin_id),
            max_days: None,
        },
        Entry {
            key: "marketing-lesen",
            title: "Ordner Marketing, lesen",
            section: "Ordner",
            system: "files",
            name: "Marketing",
            tech: "\\\\fs01\\Daten\\Marketing",
            level: "Lesen",
            risk: "low",
            description: "Nur befristet für Projekte",
            owner: lang,
            max_days: Some(180),
        },
        Entry {
            key: "angebote",
            title: "Postfach angebote@, senden als",
            section: "Microsoft 365",
            system: "exchange",
            name: "Postfach angebote@",
            tech: "Exchange Online",
            level: "Senden als",
            risk: "medium",
            description: "",
            owner: kraemer,
            max_days: None,
        },
        Entry {
            key: "finanzen",
            title: "Ordner Finanzen, ändern",
            section: "Ordner",
            system: "files",
            name: "Finanzen",
            tech: "\\\\fs01\\Daten\\Finanzen",
            level: "Ändern",
            risk: "high",
            description: "Jahresabschluss und Planung",
            owner: graf,
            max_days: Some(365),
        },
        Entry {
            key: "messe",
            title: "Team Messe",
            section: "Microsoft 365",
            system: "entra",
            name: "Team Messe",
            tech: "Cloud-Gruppe",
            level: "Mitglied",
            risk: "low",
            description: "",
            owner: kraemer,
            max_days: None,
        },
        Entry {
            key: "crm",
            title: "CRM, Benutzer",
            section: "Anwendungen",
            system: "ad",
            name: "CRM",
            tech: "GG_App_CRM",
            level: "Benutzer",
            risk: "low",
            description: "",
            owner: kraemer,
            max_days: None,
        },
        Entry {
            key: "bestellfreigabe",
            title: "ERP · Bestellungen freigeben",
            section: "Anwendungen",
            system: "manual",
            name: "ERP · Bestellungen freigeben",
            tech: "Aufgabe an die ERP-Betreuung",
            level: "Aufgabe",
            risk: "high",
            description: "Freigabe ab 5.000 €",
            owner: Some(admin_id),
            max_days: None,
        },
        Entry {
            key: "zahlungsfreigabe",
            title: "ERP · Zahlungen freigeben",
            section: "Anwendungen",
            system: "manual",
            name: "ERP · Zahlungen freigeben",
            tech: "Aufgabe an die ERP-Betreuung",
            level: "Aufgabe",
            risk: "high",
            description: "Zahlungsläufe freigeben",
            owner: graf,
            max_days: None,
        },
    ];
    for entry in extra {
        insert_catalog(&mut tx, &mut catalog, entry).await?;
    }
    sqlx::query("UPDATE catalog SET privileged = true, max_hours = 8 WHERE id = $1")
        .bind(catalog["webshop-admin"])
        .execute(&mut *tx)
        .await?;
    // Technical targets for the integration: AD groups, groups for folders (AGDLP), cloud groups, mailbox permissions.
    sqlx::query(
        "UPDATE catalog SET target = CASE system
             WHEN 'ad' THEN tech
             WHEN 'files' THEN 'DL_FS_' || name || CASE WHEN level = 'Lesen' THEN '_L' ELSE '_M' END
             WHEN 'entra' THEN CASE WHEN tech LIKE 'LIC_%' THEN tech ELSE name END
             WHEN 'exchange' THEN 'angebote@example.com:SendAs'
             ELSE '' END",
    )
    .execute(&mut *tx)
    .await?;

    // Segregation of duties.
    for (a, b, reason) in [
        ("erp:Einkauf", "bestellfreigabe", "Wer bestellt, gibt die Bestellung nicht selbst frei"),
        ("erp:Buchhaltung", "zahlungsfreigabe", "Wer Buchungen erfasst, gibt keine Zahlungen frei"),
    ] {
        let (a, b) = (catalog[a].min(catalog[b]), catalog[a].max(catalog[b]));
        sqlx::query("INSERT INTO catalog_conflicts (a_id, b_id, reason) VALUES ($1, $2, $3)")
            .bind(a)
            .bind(b)
            .bind(reason)
            .execute(&mut *tx)
            .await?;
    }

    // Roles with rules.
    insert_role(
        &mut tx,
        holding,
        "Basisrolle",
        "Grundausstattung für alle Mitarbeitenden",
        Some(admin_id),
        true,
        None,
        None,
        Some(60),
        &[catalog["allgemein"], catalog["e3"]],
    )
    .await?;
    for dept in DEPTS {
        let owner = match dept {
            "Vertrieb" => kraemer,
            "Buchhaltung" => graf,
            "Marketing" => lang,
            _ => Some(admin_id),
        };
        let recertified = if dept == "Marketing" { Some(400) } else { Some(48) };
        insert_role(
            &mut tx,
            dept_area[dept],
            &format!("Rolle {dept}"),
            &format!("Alles, was die Abteilung {dept} täglich braucht"),
            owner,
            true,
            Some(dept),
            None,
            recertified,
            &[catalog[&format!("ordner:{dept}")], catalog[&format!("team:{dept}")], catalog[&format!("erp:{dept}")]],
        )
        .await?;
    }
    insert_role(
        &mut tx,
        dept_area["Vertrieb"],
        "Innendienst",
        "Angebotsbearbeitung",
        kraemer,
        true,
        None,
        Some("Innendienst"),
        Some(48),
        &[catalog["angebote"]],
    )
    .await?;
    let messeteam = insert_role(
        &mut tx,
        vertrieb_gmbh,
        "Messeteam",
        "Mitarbeit an Messen, nur auf Antrag",
        kraemer,
        false,
        None,
        None,
        None,
        &[catalog["messe"]],
    )
    .await?;

    // Persons; their roles and rights follow from the rules.
    let mut person_ids: HashMap<&str, i64> = HashMap::new();
    for p in &PEOPLE {
        let (entry_date, entry_in) = match p.entry.strip_prefix('+') {
            Some(days) => (None, days.parse::<i32>().ok()),
            None => (Some(p.entry), None),
        };
        let location = if matches!(p.dept, "Einkauf") { "Leipzig" } else { "Hamburg" };
        let cost_center = match p.dept {
            "Vertrieb" => "4100",
            "Marketing" => "4200",
            "Einkauf" => "5100",
            "Buchhaltung" => "1100",
            _ => "1200",
        };
        let number = format!("P-{}", 1001 + person_ids.len());
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, exit_date,
                                  personnel_no, location, cost_center, contract)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, COALESCE($9::date, current_date + $11::int), current_date + $10::int,
                     $12, $13, $14, 'Festanstellung')
             RETURNING id",
        )
        .bind(dept_area[p.dept])
        .bind(p.name)
        .bind(p.initials)
        .bind(p.email)
        .bind(p.dept)
        .bind(p.function)
        .bind(p.manager)
        .bind(p.status)
        .bind(entry_date)
        .bind(p.exit_in)
        .bind(entry_in)
        .bind(&number)
        .bind(location)
        .bind(cost_center)
        .fetch_one(&mut *tx)
        .await?;
        person_ids.insert(p.name, id);
    }
    // Managers as links, as far as they exist as persons.
    sqlx::query("UPDATE persons p SET manager_id = m.id FROM persons m WHERE m.name = p.manager AND m.id <> p.id")
        .execute(&mut *tx)
        .await?;
    // An external service provider with sponsor and end date, a technical account with a responsible person.
    let external: i64 = sqlx::query_scalar(
        "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, exit_date, kind,
                              personnel_no, location, contract, sponsor_id, manager_id)
         VALUES ($1, 'Ben Seidel', 'BS', 'b.seidel@agentur.example', 'Marketing', 'Webshop-Entwicklung', 'Petra Lang', 'active',
                 current_date - 40, current_date + 10, 'external', 'E-2001', 'Hamburg', 'Dienstleistung', $2, $2)
         RETURNING id",
    )
    .bind(dept_area["Marketing"])
    .bind(person_ids["Petra Lang"])
    .fetch_one(&mut *tx)
    .await?;
    person_ids.insert("Ben Seidel", external);
    let technical: i64 = sqlx::query_scalar(
        "INSERT INTO persons (area_id, name, initials, email, dept, function, manager, status, entry_date, kind, personnel_no,
                              location, sponsor_id)
         VALUES ($1, 'svc-scan', 'SC', '', 'IT', 'Scannt Eingangspost in den Ordner Allgemein', '', 'active', '2024-01-15',
                 'technical', 'T-3001', 'Hamburg', $2)
         RETURNING id",
    )
    .bind(dept_area["IT"])
    .bind(person_ids["Mehmet Fuchs"])
    .fetch_one(&mut *tx)
    .await?;
    person_ids.insert("svc-scan", technical);
    rights::sync_roles(&mut tx, None, None).await?;

    // Link accounts with persons: against self-approval, for managers, with email for notifications.
    for (username, person) in [
        ("t.kraemer", "Thomas Krämer"),
        ("p.lang", "Petra Lang"),
        ("c.graf", "Claudia Graf"),
        ("e.kaya", "Elif Kaya"),
        ("m.fuchs", "Mehmet Fuchs"),
        ("j.roth", "Jan Roth"),
    ] {
        sqlx::query(
            "UPDATE accounts SET person_id = $1, email = (SELECT email FROM persons WHERE id = $1) WHERE id = $2",
        )
        .bind(person_ids[person])
        .bind(account_ids[username])
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("UPDATE accounts SET email = 'personal@example.com' WHERE id = $1")
        .bind(account_ids["personal"])
        .execute(&mut *tx)
        .await?;

    // Direct rights: a time-limited exception, a segregation of duties violation, an unlimited one.
    let direct: [(&str, &str, &str, bool, Option<i32>, Chain); 6] = [
        (
            "Anna Becker",
            "crm",
            "direkt von Thomas Krämer",
            false,
            None,
            vec![step("Direkt erteilt", "von Thomas Krämer")],
        ),
        (
            "Thomas Krämer",
            "crm",
            "direkt von Administrator",
            false,
            None,
            vec![step("Direkt erteilt", "von Administrator")],
        ),
        (
            "Jonas Weber",
            "crm",
            "direkt von Thomas Krämer",
            false,
            None,
            vec![step("Direkt erteilt", "von Thomas Krämer: zum Start")],
        ),
        (
            "Anna Becker",
            "marketing-lesen",
            "Ausnahme Projekt Katalog",
            true,
            Some(8),
            vec![
                step("Antrag 2026-0871", "Projekt Katalog · beantragt von Thomas Krämer"),
                step("Genehmigung", "Petra Lang (Daten-Owner)"),
                step("Befristet", "bis Projektende"),
                step("\\\\fs01\\Daten\\Marketing", "ACL: DL_FS_Marketing_L = Lesen"),
            ],
        ),
        (
            "Markus Schulz",
            "bestellfreigabe",
            "Vertretung Einkaufsleitung",
            true,
            None,
            vec![
                step("Vertretung", "Einkaufsleitung während der Elternzeit von Jan Roth"),
                step("Ausnahme Funktionstrennung", "bewusst übergangen, wird rezertifiziert"),
                step("Aufgabe an ERP-Betreuung", "von Mehmet Fuchs umgesetzt"),
            ],
        ),
        (
            "Tim Roth",
            "crm",
            "direkt von Claudia Graf",
            false,
            None,
            vec![
                step("Direkt erteilt", "von Claudia Graf: Auswertungen für das Controlling"),
                step("GG_App_CRM", "Active Directory"),
            ],
        ),
    ];
    for (person, key, source, exception, valid_in, chain) in direct {
        sqlx::query(
            "INSERT INTO person_grants (person_id, catalog_id, source, exception, chain, valid_until, granted_by)
             VALUES ($1, $2, $3, $4, $5::jsonb, current_date + $6, 'Beispieldaten')",
        )
        .bind(person_ids[person])
        .bind(catalog[key])
        .bind(source)
        .bind(exception)
        .bind(serde_json::to_string(&chain)?)
        .bind(valid_in)
        .execute(&mut *tx)
        .await?;
    }

    // Open requests, submitted by accounts with "request".
    let requests: [(&str, Option<&str>, Option<i64>, &str, &str, &str, Option<i32>); 4] = [
        (
            "Tim Roth",
            Some("finanzen"),
            None,
            "Vertretung im Controlling ab Dezember",
            "personal",
            "Personalabteilung",
            Some(120),
        ),
        ("Jonas Weber", None, Some(messeteam), "Mitarbeit an der Messe 2027", "e.kaya", "Elif Kaya", None),
        ("Elif Kaya", Some("crm"), None, "Kundenkontakte im Außendienst", "personal", "Personalabteilung", None),
        (
            "Sara Nowak",
            Some("zahlungsfreigabe"),
            None,
            "Vertretung Zahlungsläufe",
            "personal",
            "Personalabteilung",
            None,
        ),
    ];
    for (person, key, role, reason, by, by_name, valid_in) in requests {
        let person_id = person_ids[person];
        let catalog_id = key.map(|key| catalog[key]);
        let adding: Vec<i64> = catalog_id.into_iter().collect();
        let found = rights::conflicts(&mut tx, person_id, &adding).await?;
        let (target, risk): (String, String) = match (catalog_id, role) {
            (Some(id), _) => {
                sqlx::query_as("SELECT title, risk FROM catalog WHERE id = $1").bind(id).fetch_one(&mut *tx).await?
            }
            (None, Some(id)) => {
                sqlx::query_as("SELECT 'Rolle ' || name, COALESCE(bt_role_risk(id), 'low') FROM roles WHERE id = $1")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?
            }
            _ => continue,
        };
        let (custom, has_owner): (Vec<String>, bool) = match (catalog_id, role) {
            (Some(id), _) => {
                sqlx::query_as("SELECT chain, owner_id IS NOT NULL FROM catalog WHERE id = $1")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?
            }
            (None, Some(id)) => {
                sqlx::query_as("SELECT chain, owner_id IS NOT NULL FROM roles WHERE id = $1")
                    .bind(id)
                    .fetch_one(&mut *tx)
                    .await?
            }
            _ => continue,
        };
        let chain =
            crate::approvals::slugs(&crate::approvals::chain_for(&custom, model::dto::Risk::parse(&risk), has_owner));
        sqlx::query(
            "INSERT INTO requests (person_id, catalog_id, role_id, target_name, change, reason, requested_by, requested_by_name,
                                   status, created_at, valid_until, approvals_needed, conflict, chain)
             VALUES ($1, $2, $3, $4, 'grant', $5, $6, $7, 'open', now() - interval '1 day', current_date + $8, $9, $10, $11)",
        )
        .bind(person_id)
        .bind(catalog_id)
        .bind(role)
        .bind(&target)
        .bind(reason)
        .bind(account_ids[by])
        .bind(by_name)
        .bind(valid_in)
        .bind(chain.len().clamp(1, 3) as i16)
        .bind(found.join("; "))
        .bind(&chain)
        .execute(&mut *tx)
        .await?;
    }

    // A query on the request for Tim Roth.
    sqlx::query(
        "INSERT INTO request_comments (request_id, account_id, name, text)
         SELECT r.id, $2, 'Claudia Graf', 'Ab wann genau und wie lange? Bitte mit Enddatum der Vertretung.'
         FROM requests r WHERE r.person_id = $1 AND r.status = 'open' LIMIT 1",
    )
    .bind(person_ids["Tim Roth"])
    .bind(account_ids["c.graf"])
    .execute(&mut *tx)
    .await?;

    // Cost per month for licences and applications (evaluation under Reports).
    for (title, cost) in [
        ("Lizenz Microsoft 365 E3", 33.70),
        ("CRM, Benutzer", 25.00),
        ("ERP · Lesezugriff", 12.00),
        ("ERP · Aufträge erfassen", 18.00),
        ("ERP · Buchungen erfassen", 18.00),
        ("ERP · Zahlungen freigeben", 18.00),
    ] {
        sqlx::query("UPDATE catalog SET monthly_cost = $2::numeric WHERE title = $1")
            .bind(title)
            .bind(cost)
            .execute(&mut *tx)
            .await?;
    }

    // Checklists for joining and leaving; due date in days relative to the reference date.
    let templates: [(&str, &str, &str, i64, i32); 7] = [
        ("join", "Laptop und Zugänge vorbereiten", "Gerät einrichten, Konto anlegen lassen", it_ops, -3),
        ("join", "Zutrittskarte ausgeben", "Karte am ersten Tag übergeben, unter Ausstattung eintragen", hr, 0),
        ("join", "Einarbeitungsplan besprechen", "Erste Woche, Ansprechpersonen, Ziele", managers, 0),
        ("join", "Sicherheitsunterweisung", "Datenschutz und Informationssicherheit, Teilnahme bestätigen", hr, 5),
        ("leave", "Abschlussgespräch", "Übergabe der Aufgaben klären", hr, -5),
        ("leave", "Postfach-Weiterleitung einrichten", "Abwesenheitsnotiz und Weiterleitung für 3 Monate", it_ops, 0),
        ("leave", "Laptop und Handy zurücknehmen", "Daten sichern, Gerät zurücksetzen", it_ops, 0),
    ];
    for (position, (kind, title, hint, group, days)) in templates.into_iter().enumerate() {
        sqlx::query("INSERT INTO checklist_templates (kind, title, hint, group_id, days, position) VALUES ($1, $2, $3, $4, $5, $6)")
            .bind(kind)
            .bind(title)
            .bind(hint)
            .bind(group)
            .bind(days)
            .bind(position as i32)
            .execute(&mut *tx)
            .await?;
    }

    // Questions to the manager on joining (My team): only created if ticked.
    for (position, (title, hint, group, days)) in [
        ("Laptop nötig?", "Gerät einrichten und am ersten Tag übergeben", it_ops, -3),
        ("Diensthandy nötig?", "Gerät mit Vertrag einrichten", it_ops, -3),
        ("Zutrittskarte nötig?", "Karte am ersten Tag übergeben", hr, 0),
    ]
    .into_iter()
    .enumerate()
    {
        sqlx::query(
            "INSERT INTO checklist_templates (kind, title, hint, group_id, days, position, ask_manager) VALUES ('join', $1, $2, $3, $4, $5, true)",
        )
        .bind(title)
        .bind(hint)
        .bind(group)
        .bind(days)
        .bind(10 + position as i32)
        .execute(&mut *tx)
        .await?;
    }

    // Equipment: keys and cards are issued by HR, devices by IT operations.
    let assets: [(&str, &str, &str, i64, i64); 6] = [
        ("key", "Schlüssel Lager 1", "Lager, Tor 1 und Nebeneingang", logistik_gmbh, hr),
        ("key", "Schlüssel Büro 2.14", "Vertrieb, 2. OG", vertrieb_gmbh, hr),
        ("card", "Karte 0815", "Haupteingang und Tiefgarage", holding, hr),
        ("card", "Karte 0816", "Haupteingang", holding, hr),
        ("device", "Laptop NB-0042", "ThinkPad, vorbereitet für den Vertrieb", vertrieb_gmbh, it_ops),
        ("device", "Diensthandy H-17", "iPhone mit Dienstvertrag", vertrieb_gmbh, it_ops),
    ];
    let mut asset_ids: HashMap<&str, i64> = HashMap::new();
    for (kind, label, description, area, group) in assets {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO assets (area_id, kind, label, description, group_id) VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(area)
        .bind(kind)
        .bind(label)
        .bind(description)
        .bind(group)
        .fetch_one(&mut *tx)
        .await?;
        asset_ids.insert(label, id);
    }
    // Lea Hoffmann is leaving soon: her card and the work phone must be returned. Ben Seidel has the storeroom key for a limited time.
    for (label, person, due_in, by) in [
        ("Karte 0815", "Lea Hoffmann", None, "Personalabteilung"),
        ("Diensthandy H-17", "Lea Hoffmann", None, "IT-Betrieb"),
        ("Schlüssel Lager 1", "Ben Seidel", Some(-2), "Personalabteilung"),
    ] {
        sqlx::query(
            "INSERT INTO asset_issues (asset_id, person_id, issued_at, issued_by, due_back)
             VALUES ($1, $2, now() - interval '200 days', $3, CASE WHEN $4::int IS NULL THEN NULL ELSE current_date + $4::int END)",
        )
        .bind(asset_ids[label])
        .bind(person_ids[person])
        .bind(by)
        .bind(due_in)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE assets SET status = 'issued' WHERE id = $1")
            .bind(asset_ids[label])
            .execute(&mut *tx)
            .await?;
    }
    crate::checklists::sync(&mut tx, None).await?;

    // History for the dashboard: earlier fulfilled requests of the last four weeks for directly
    // granted rights that the persons have today (on weekdays, decision hours later).
    sqlx::query(
        "WITH picked AS (
            SELECT g.person_id, g.catalog_id, c.title, row_number() OVER (ORDER BY g.id) AS n
            FROM person_grants g JOIN catalog c ON c.id = g.catalog_id WHERE g.role_id IS NULL ORDER BY g.id LIMIT 24),
         dated AS (
            SELECT *, (current_date - (2 + (n * 7) % 26)::int)::timestamp + time '08:30' + make_interval(mins => ((n * 47) % 420)::int) AS raw FROM picked),
         workday AS (
            SELECT *, raw - make_interval(days => GREATEST(EXTRACT(ISODOW FROM raw)::int - 5, 0)) AS created FROM dated)
         INSERT INTO requests (person_id, catalog_id, target_name, change, reason, requested_by_name, status,
                               decided_by_name, decided_at, created_at, chain)
         SELECT person_id, catalog_id, title, 'grant', 'Beispieldaten: früherer Antrag', 'Personalabteilung', 'approved',
                'Claudia Graf', created + make_interval(hours => (2 + (n % 3) * 10)::int), created, '{area}'
         FROM workday",
    )
    .execute(&mut *tx)
    .await?;

    // Running recertification in the sales company.
    let review: i64 = sqlx::query_scalar(
        "INSERT INTO reviews (area_id, title, due_date, created_by_name) VALUES ($1, $2, current_date + 21, 'Administrator') RETURNING id",
    )
    .bind(vertrieb_gmbh)
    .bind("Rezertifizierung Q4 · Beispiel Vertrieb GmbH")
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO review_items (review_id, person_id, catalog_id, is_role, what, source)
         SELECT $1, g.person_id, g.catalog_id, false, c.title, g.source
         FROM person_grants g JOIN persons p ON p.id = g.person_id JOIN catalog c ON c.id = g.catalog_id
         WHERE g.role_id IS NULL AND p.left_at IS NULL AND $2 = ANY (bt_area_path(p.area_id))",
    )
    .bind(review)
    .bind(vertrieb_gmbh)
    .execute(&mut *tx)
    .await?;

    // Recurring: half-yearly, reviewers are the managers.
    sqlx::query(
        "INSERT INTO review_schedules (area_id, title, every_months, next_start, days, reviewer, created_by_name)
         VALUES ($1, 'Halbjährliche Rezertifizierung Vertrieb GmbH', 6, current_date + 30, 21, 'manager', 'Administrator')",
    )
    .bind(vertrieb_gmbh)
    .execute(&mut *tx)
    .await?;

    tx.commit().await?;
    audit::record(
        st,
        "System",
        "beispieldaten",
        "Holding mit zwei Tochterfirmen, 6 Gruppen, 8 Konten, 14 Personen (eine extern, ein technisches Konto), 8 Rollen, \
         2 Regeln zur Funktionstrennung, ein Zeitplan für die Rezertifizierung",
    )
    .await?;
    Ok(())
}

/// Records what belongs to the sample data so that it can be removed in one step before
/// going live. At this point everything except the first administrator is sample data.
async fn mark_demo(st: &AppState, admin_id: i64) -> Result<(), BoxError> {
    let mut tx = scoped(&st.pool, admin_id).await?;
    for (kind, table) in [
        ("person", "persons"),
        ("group", "groups"),
        ("area", "areas"),
        ("catalog", "catalog"),
        ("role", "roles"),
        ("connector", "connectors"),
        ("asset", "assets"),
        ("template", "checklist_templates"),
        ("review", "reviews"),
        ("schedule", "review_schedules"),
    ] {
        sqlx::query(&format!(
            "INSERT INTO demo_objects (kind, object_id) SELECT '{kind}', id FROM {table} ON CONFLICT DO NOTHING"
        ))
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("INSERT INTO demo_objects (kind, object_id) SELECT 'account', id FROM accounts WHERE id <> $1 ON CONFLICT DO NOTHING")
        .bind(admin_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

/// Login name as in AD: first letter of the first name and surname, without umlauts.
fn sam(name: &str) -> String {
    let mut parts = name.split_whitespace();
    let first = parts.next().unwrap_or("");
    let last = parts.last().unwrap_or(first);
    let plain = |s: &str| -> String {
        s.to_lowercase()
            .replace('ä', "ae")
            .replace('ö', "oe")
            .replace('ü', "ue")
            .replace('ß', "ss")
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .collect()
    };
    if name.contains(' ') {
        format!("{}{}", plain(first).chars().next().unwrap_or('x'), plain(last))
    } else {
        plain(name)
    }
}

/// Example for the integration: existing rights count as fulfilled (except for persons who have yet
/// to join: their tasks stay open). A sample agent delivers a snapshot from
/// AD, Entra ID, file server and Exchange with typical deviations.
async fn connected(st: &AppState, owner: &PgPool, admin_id: i64) -> Result<(), BoxError> {
    let mut tx = owner.begin().await?;
    sqlx::query("SELECT set_config('bt.maintenance', 'on', true)").execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO grant_effective (person_id, catalog_id, since)
         SELECT DISTINCT g.person_id, g.catalog_id, now() - interval '200 days' FROM person_grants g JOIN persons p ON p.id = g.person_id
         WHERE p.entry_date <= current_date ON CONFLICT DO NOTHING",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM tasks t USING grant_effective e WHERE e.person_id = t.person_id AND e.catalog_id = t.catalog_id",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE tasks SET created_at = now() - interval '1 day', updated_at = now() - interval '1 day'")
        .execute(&mut *tx)
        .await?;
    sqlx::query("SELECT set_config('bt.maintenance', '', true)").execute(&mut *tx).await?;
    tx.commit().await?;

    let mut tx = scoped(&st.pool, admin_id).await?;
    let connector: i64 =
        sqlx::query_scalar("INSERT INTO connectors (name, token_hash, writes) VALUES ($1, $2, false) RETURNING id")
            .bind("Agent srv-mgmt01 (Beispiel)")
            .bind(sha256_hex(random_token().as_bytes()))
            .fetch_one(&mut *tx)
            .await?;
    let details: HashMap<i64, (String, String, Option<i64>)> = sqlx::query_as::<_, (i64, String, String, Option<i64>)>(
        "SELECT p.id, p.dept, p.function, p.manager_id FROM persons p",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(id, dept, function, manager)| (id, (dept, function, manager)))
    .collect();
    let persons: Vec<(i64, String, String, String, String, bool)> = sqlx::query_as(
        "SELECT id, name, email, personnel_no, kind, entry_date > current_date FROM persons ORDER BY id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let effective: Vec<(i64, String, String)> = sqlx::query_as(
        "SELECT e.person_id, c.system, c.target FROM grant_effective e JOIN catalog c ON c.id = e.catalog_id WHERE c.target <> ''",
    )
    .fetch_all(&mut *tx)
    .await?;
    let login_of: HashMap<i64, String> = persons.iter().map(|p| (p.0, sam(&p.1))).collect();
    let mail_of: HashMap<i64, String> = persons.iter().map(|p| (p.0, p.2.clone())).collect();
    let iso = chrono_like;

    let mut ad_accounts = Vec::new();
    let mut entra_accounts = Vec::new();
    for (id, name, email, personnel_no, kind, joining) in &persons {
        let login = &login_of[id];
        let logon = match name.as_str() {
            "Markus Schulz" => iso(130),
            _ if *joining => String::new(),
            _ => iso(id % 4),
        };
        // Lea Hoffmann without a personnel number in AD: matched via the email address.
        let employee_id = if name == "Lea Hoffmann" { String::new() } else { personnel_no.clone() };
        ad_accounts.push(agent::DirAccount {
            id: format!("ad-{id:04}"),
            login: login.clone(),
            name: name.clone(),
            mail: email.clone(),
            employee_id,
            enabled: true,
            last_logon: logon.clone(),
            created: iso(900),
            ou: if kind == "technical" {
                "Beispiel/Dienstkonten".into()
            } else {
                format!("Beispiel/{}", details[id].0)
            },
            department: details[id].0.clone(),
            title: details[id].1.clone(),
            manager: details[id].2.and_then(|m| login_of.get(&m).cloned()).unwrap_or_default(),
        });
        if kind != "technical" {
            entra_accounts.push(agent::DirAccount {
                id: format!("entra-{id:04}"),
                login: email.clone(),
                name: name.clone(),
                mail: email.clone(),
                employee_id: personnel_no.clone(),
                enabled: true,
                last_logon: logon,
                created: iso(900),
                ..Default::default()
            });
        }
    }
    // Departed but still active, and a service account without a person.
    for (id, login, name) in
        [("ad-9001", "kschmidt", "Karin Schmidt"), ("ad-9002", "svc_backup", "Dienst Datensicherung")]
    {
        ad_accounts.push(agent::DirAccount {
            id: id.into(),
            login: login.into(),
            name: name.into(),
            enabled: true,
            last_logon: iso(40),
            created: iso(2000),
            ..Default::default()
        });
    }
    let mut ad_groups: HashMap<String, Vec<String>> = HashMap::new();
    let mut entra_groups: HashMap<String, Vec<String>> = HashMap::new();
    let mut send_as: Vec<String> = Vec::new();
    for (person, system, target) in &effective {
        match system.as_str() {
            "ad" | "files" => ad_groups.entry(target.clone()).or_default().push(login_of[person].clone()),
            "entra" => entra_groups.entry(target.clone()).or_default().push(mail_of[person].clone()),
            "exchange" => send_as.push(mail_of[person].clone()),
            _ => {}
        }
    }
    // Deviations: missing in AD, actual without target, account without person, external in the team.
    if let Some(members) = ad_groups.get_mut("DL_FS_Einkauf_M") {
        members.retain(|m| m != "mschulz");
    }
    ad_groups.entry("GG_Webshop_Admin".into()).or_default().push("lhoffmann".into());
    ad_groups.entry("DL_FS_Finanzen_M".into()).or_default().push("troth".into());
    ad_groups.entry("GG_App_CRM".into()).or_default().push("kschmidt".into());
    entra_groups.entry("Team Vertrieb".into()).or_default().push("b.seidel@agentur.example".into());
    // Global groups per department (members like the folder group), for the access paths on folders.
    for dept in DEPTS {
        if let Some(members) = ad_groups.get(&format!("DL_FS_{dept}_M")).cloned() {
            ad_groups.insert(format!("GG_{dept}"), members);
        }
    }
    let mut usage: HashMap<String, String> = HashMap::new();
    usage.insert("troth".into(), iso(200));
    usage.insert("abecker".into(), iso(2));
    let groups = |map: HashMap<String, Vec<String>>,
                  with_usage: Option<(&str, &HashMap<String, String>)>|
     -> Vec<agent::DirGroup> {
        let mut list: Vec<agent::DirGroup> = map
            .into_iter()
            .map(|(name, members)| agent::DirGroup {
                usage: match with_usage {
                    Some((group, usage)) if group == name => usage.clone(),
                    _ => HashMap::new(),
                },
                // AGDLP: behind every folder group stands the department's global group.
                groups: name
                    .strip_prefix("DL_FS_")
                    .and_then(|r| r.strip_suffix("_M"))
                    .filter(|d| DEPTS.contains(d))
                    .map(|d| vec![format!("GG_{d}")])
                    .unwrap_or_default(),
                description: String::new(),
                name,
                members,
            })
            .collect();
        list.sort_by(|a, b| a.name.cmp(&b.name));
        list
    };

    let ace = |path: &str, identity: &str, kind: &str, rights: &str, inherited: bool| agent::Ace {
        path: path.into(),
        identity: identity.into(),
        sid: if kind == "orphan" { identity.into() } else { String::new() },
        kind: kind.into(),
        rights: rights.into(),
        inherited,
        deny: false,
    };
    let mut acls = Vec::new();
    let folders: Vec<(String, String, String)> =
        sqlx::query_as("SELECT tech, target, level FROM catalog WHERE system = 'files' ORDER BY tech, level")
            .fetch_all(&mut *tx)
            .await?;
    for (path, target, level) in &folders {
        acls.push(ace(path, "VORDEFINIERT\\Administratoren", "builtin", "FullControl", true));
        if target == "DL_FS_Finanzen_M" {
            // Target group missing, an old group instead.
            acls.push(ace(path, "BEISPIEL\\GG_Finanzen_Alt", "group", "Modify", false));
        } else {
            acls.push(ace(
                path,
                &format!("BEISPIEL\\{target}"),
                "group",
                if level == "Lesen" { "ReadAndExecute" } else { "Modify" },
                false,
            ));
        }
    }
    acls.push(ace("\\\\fs01\\Daten\\Marketing", "BEISPIEL\\lhoffmann", "user", "Modify", false));
    acls.push(ace("\\\\fs01\\Scans", "Jeder", "everyone", "ReadAndExecute", false));
    acls.push(ace("\\\\fs01\\Installationen", "BEISPIEL\\Domänen-Benutzer", "everyone", "Modify", false));
    acls.push(ace(
        "\\\\fs01\\Daten\\Bilder",
        "S-1-5-21-1004336348-1177238915-682003330-1107",
        "orphan",
        "Modify",
        false,
    ));
    acls.push(ace("\\\\fs01\\Daten\\Bilder", "BEISPIEL\\DL_FS_Marketing_M", "group", "Modify", true));

    let mut permissions: Vec<agent::MailboxPermission> = send_as
        .into_iter()
        .map(|login| agent::MailboxPermission { mailbox: "angebote@example.com".into(), login, right: "SendAs".into() })
        .collect();
    permissions.push(agent::MailboxPermission {
        mailbox: "angebote@example.com".into(),
        login: "e.kaya@example.com".into(),
        right: "SendAs".into(),
    });
    permissions.push(agent::MailboxPermission {
        mailbox: "angebote@example.com".into(),
        login: "a.becker@example.com".into(),
        right: "FullAccess".into(),
    });

    let snapshot = agent::Snapshot {
        host: "srv-mgmt01".into(),
        systems: agent::Systems {
            ad: Some(agent::Directory {
                accounts: ad_accounts,
                groups: groups(ad_groups, Some(("GG_App_CRM", &usage))),
            }),
            entra: Some(agent::Directory { accounts: entra_accounts, groups: groups(entra_groups, None) }),
            files: Some(agent::Files { acls }),
            exchange: Some(agent::Exchange { permissions }),
        },
        errors: Vec::new(),
    };
    sqlx::query("INSERT INTO directory_links (system, login, person_id, note, by_name) VALUES ('ad', 'svc_backup', NULL, $1, 'Beispieldaten')")
        .bind("Dienstkonto der Datensicherung, Owner IT-Betrieb")
        .execute(&mut *tx)
        .await?;
    let source = agent::Agent { id: connector, name: "srv-mgmt01 (Beispiel)".into(), writes: false };
    // History of the last 24 hours for the timeline: a delivery every 15 minutes, for the
    // file server two with a warning (share not readable). The real delivery follows below.
    sqlx::query(
        "INSERT INTO connector_runs (system, connector_id, source, at, state, detail)
         SELECT s.system, $1, $2, now() - make_interval(mins => m * 15),
                CASE WHEN s.system = 'files' AND m IN (36, 37) THEN 'warn' ELSE 'ok' END,
                CASE WHEN s.system = 'files' AND m IN (36, 37) THEN 'Freigabe \\\\fs01\\Archiv nicht lesbar (Zugriff verweigert)' ELSE '' END
         FROM (VALUES ('ad'), ('entra'), ('files'), ('exchange')) AS s (system), generate_series(1, 96) AS m",
    )
    .bind(connector)
    .bind(&source.name)
    .execute(&mut *tx)
    .await?;
    let (_, summary) = agent::ingest(&mut tx, &source, &snapshot)
        .await
        .map_err(|err| format!("Beispiel-Abgleich: {}", err.message))?;
    tx.commit().await?;
    audit::record(st, "Agent srv-mgmt01 (Beispiel)", "abgleich", &summary).await?;
    Ok(())
}

/// Timestamp `days` days ago in ISO 8601 format (UTC, without a time library).
fn chrono_like(days: i64) -> String {
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let secs = now - days * 86_400;
    let (day, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Convert days since 1970 into a date (algorithm after Howard Hinnant).
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:00Z", rest / 3600, (rest % 3600) / 60)
}

#[cfg(test)]
mod tests {
    #[test]
    fn logins_and_dates() {
        assert_eq!(super::sam("Thomas Krämer"), "tkraemer");
        assert_eq!(super::sam("svc-scan"), "svc-scan");
        assert_eq!(super::chrono_like(0).len(), 20);
        assert!(
            super::chrono_like(400).starts_with(&(super::chrono_like(0)[..4].parse::<i32>().unwrap() - 1).to_string())
        );
    }
}
