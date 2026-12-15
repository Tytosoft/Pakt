//! Log lines in plain text: 'rezertifizierung_behalten · details' becomes 'Recertification: keep' with the
//! details after it. The key is kept as a tooltip. The log itself (reports) still shows the keys.

use crate::i18n::{is_english, t};

fn label(key: &str) -> Option<&'static str> {
    Some(match key {
        "anmeldung" => "Anmeldung",
        "anmeldung_fehlgeschlagen" => "Anmeldung fehlgeschlagen",
        "abweichung_geklaert" => "Abweichung geklärt",
        "aenderung_beantragt" => "Änderung beantragt",
        "aenderung_bestaetigt" => "Änderung bestätigt",
        "agent_abgewiesen" => "Agent abgewiesen",
        "agent_aktualisierung" => "Agent aktualisiert",
        "agent_angelegt" => "Agent angelegt",
        "agent_geaendert" => "Agent geändert",
        "agent_code_neu" => "Einmal-Code für Agent erneuert",
        "agent_schluessel_neu" => "Schlüssel eines Agenten erneuert",
        "ansicht_geteilt" => "Ansicht geteilt",
        "antrag_abgelehnt" => "Antrag abgelehnt",
        "antrag_freigegeben" => "Freigabe erteilt",
        "antrag_genehmigt" => "Antrag genehmigt",
        "antrag_kommentiert" => "Rückfrage zu einem Antrag",
        "antrag_zurueckgezogen" => "Antrag zurückgezogen",
        "antrag_gestellt" => "Antrag gestellt",
        "sammelantrag_gestellt" => "Sammelantrag gestellt",
        "api_schluessel_angelegt" => "API-Schlüssel angelegt",
        "api_schluessel_widerrufen" => "API-Schlüssel widerrufen",
        "auskunft_erstellt" => "Auskunft erstellt",
        "ausstattung_angelegt" => "Ausstattung angelegt",
        "ausstattung_ausgegeben" => "Ausstattung ausgegeben",
        "ausstattung_geaendert" => "Ausstattung geändert",
        "austritt_aufgehoben" => "Austritt aufgehoben",
        "austritt_sofort" => "Austritt sofort",
        "beispieldaten_entfernt" => "Beispieldaten entfernt",
        "bereich_angelegt" => "Bereich angelegt",
        "bereich_geaendert" => "Bereich geändert",
        "bereich_geloescht" => "Bereich gelöscht",
        "bericht_exportiert" => "Bericht exportiert",
        "bestaetigung_fehlgeschlagen" => "Bestätigung fehlgeschlagen",
        "checklistenvorlage_angelegt" => "Checklistenvorlage angelegt",
        "checklistenvorlage_geaendert" => "Checklistenvorlage geändert",
        "checklistenvorlage_geloescht" => "Checklistenvorlage gelöscht",
        "einrichtung" => "Einrichtung",
        "einrichtung_hinweis" => "Einrichtungshinweis",
        "einstellung_geaendert" => "Einstellung geändert",
        "einstellung_geprueft" => "Einstellung geprüft",
        "einstellung_zurueckgesetzt" => "Einstellung zurückgesetzt",
        "erneut_bestaetigt" => "Erneut bestätigt",
        "fristen_geaendert" => "Fristen geändert",
        "funktionstrennung_angelegt" => "Funktionstrennung angelegt",
        "funktionstrennung_entfernt" => "Funktionstrennung entfernt",
        "gruppe_angelegt" => "Gruppe angelegt",
        "gruppe_geaendert" => "Gruppe geändert",
        "gruppe_geloescht" => "Gruppe gelöscht",
        "katalog_geaendert" => "Katalog geändert",
        "konto_angelegt" => "Konto angelegt",
        "konto_geaendert" => "Konto geändert",
        "konto_einstellungen" => "Kontoeinstellungen geändert",
        "konto_profil" => "Profil geändert",
        "konto_zugeordnet" => "Konto zugeordnet",
        "konto_zuordnung_geloest" => "Zuordnung eines Kontos gelöst",
        "liste_exportiert" => "Liste exportiert",
        "mitglied_entfernt" => "Mitglied entfernt",
        "mitglied_hinzugefuegt" => "Mitglied hinzugefügt",
        "passkey_eingerichtet" => "Passkey eingerichtet",
        "passkey_entfernt" => "Passkey entfernt",
        "passwort_aenderung_abgelehnt" => "Passwortänderung abgelehnt",
        "passwort_geaendert" => "Passwort geändert",
        "passwort_zurueckgesetzt" => "Passwort zurückgesetzt",
        "person_geaendert" => "Person geändert",
        "protokoll_anker_geprueft" => "Protokollanker geprüft",
        "recht_entzogen" => "Recht entzogen",
        "recht_erteilt" => "Recht erteilt",
        "rezertifizierung_behalten" => "Rezertifizierung: behalten",
        "rezertifizierung_entzogen" => "Rezertifizierung: entzogen",
        "rezertifizierung_weitergegeben" => "Rezertifizierung: weitergegeben",
        "rolle_angelegt" => "Rolle angelegt",
        "rolle_entzogen" => "Rolle entzogen",
        "rolle_zugeordnet" => "Rolle zugeordnet",
        "rolle_geloescht" => "Rolle gelöscht",
        "rolle_recht_dazu" => "Recht in Rolle aufgenommen",
        "rolle_recht_weg" => "Recht aus Rolle entfernt",
        "rollen_massenaktion" => "Rollen: Sammelaktion",
        "ruhen_beendet" => "Ruhezeit beendet",
        "ruhen_geplant" => "Ruhezeit geplant",
        "selbstpruefung" => "Selbstprüfung",
        "sitzung_beendet" => "Sitzung beendet",
        "sso_verknuepft" => "Anmeldung mit Microsoft verknüpft",
        "sso_verknuepfung_abgelehnt" => "Verknüpfung mit Microsoft abgelehnt",
        "umsetzung_eingestellt" => "Umsetzung eingestellt",
        "umsetzung_erledigt" => "Umsetzung erledigt",
        "umsetzung_fehlgeschlagen" => "Umsetzung fehlgeschlagen",
        "umsetzung_wiederholt" => "Umsetzung wiederholt",
        "update_kanal" => "Update-Kanal geändert",
        "vertretung_angelegt" => "Vertretung angelegt",
        "vertretung_beendet" => "Vertretung beendet",
        "verwaltung_geaendert" => "Verwaltung geändert",
        "verwaltung_netze" => "Netze der Verwaltung geändert",
        "zeitplan_geloescht" => "Zeitplan gelöscht",
        "zugriff_vergeben" => "Zugriff vergeben",
        "zusatzstufe_entzogen" => "Zusatzstufe entzogen",
        "zusatzstufe_vergeben" => "Zusatzstufe vergeben",
        "zweiter_faktor_eingerichtet" => "Zwei-Faktor eingerichtet",
        "zweiter_faktor_falsch" => "Zwei-Faktor-Code falsch",
        "zweiter_faktor_zurueckgesetzt" => "Zwei-Faktor zurückgesetzt",
        "ticket_angelegt" => "Ticket angelegt",
        _ => return None,
    })
}

fn is_key(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
}

/// Format unknown event keys as German text and restore umlauts.
fn from_key(key: &str) -> String {
    let text = key.replace('_', " ").replace("ae", "ä").replace("oe", "ö").replace("ue", "ü");
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str()).unwrap_or_default()
}

/// Returns (label, details, key). Lines without a key stay as they are.
pub fn plain_text(line: &str) -> (String, String, String) {
    let (head, rest) = line.split_once(" · ").unwrap_or((line, ""));
    if !is_key(head) {
        return (line.to_string(), String::new(), String::new());
    }
    let label = match label(head) {
        Some(de) => t(de).to_string(),
        // English: without a translation the key stays (as before).
        None if is_english() => head.to_string(),
        None => from_key(head),
    };
    (label, rest.to_string(), head.to_string())
}
