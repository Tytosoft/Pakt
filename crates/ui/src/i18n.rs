//! UI language. German is the source language and at the same time the key: every text
//! is in the source in German and runs through `t()` or `tf!`. For English `t()` looks up the
//! text in `i18n/en.tsv` (lines 'german<TAB>english'); if a translation is missing, the
//! German text stays. `tools/i18n-check.py` finds missing and orphaned entries.
//!
//! Texts from the service (messages, dashboard, health check, relative times) are translated by `tr()`:
//! first verbatim, then via patterns with `{}` (e.g. 'vor {} min'), otherwise piece by piece at ' · '.
//! `api.rs` sends every response through `tr_json()` once; identifiers and inputs stay unchanged.
//!
//! The language is fixed at start (stored choice, otherwise browser language) and taken over from the account
//! after login. A change reloads the page so that everything is in one language.

use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

const KEY: &str = "pakt-lang";
static ENGLISH: AtomicBool = AtomicBool::new(false);
static EN: OnceLock<HashMap<&'static str, &'static str>> = OnceLock::new();
static PATTERNS: OnceLock<Vec<(Vec<&'static str>, &'static str)>> = OnceLock::new();

fn dictionary() -> &'static HashMap<&'static str, &'static str> {
    EN.get_or_init(|| {
        include_str!("../i18n/en.tsv")
            .lines()
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .filter_map(|line| line.split_once('\t'))
            .collect()
    })
}

/// Patterns: entries with `{}` and enough fixed text, longest first (more specific before more general).
fn patterns() -> &'static Vec<(Vec<&'static str>, &'static str)> {
    PATTERNS.get_or_init(|| {
        let mut list: Vec<(Vec<&'static str>, &'static str)> = dictionary()
            .iter()
            .filter(|(key, _)| key.contains("{}"))
            .map(|(key, value)| (key.split("{}").collect::<Vec<_>>(), *value))
            .filter(|(parts, _)| {
                parts.iter().map(|p| p.chars().filter(|c| c.is_alphabetic()).count()).sum::<usize>() >= 3
            })
            .collect();
        list.sort_by_key(|(parts, _)| std::cmp::Reverse(parts.iter().map(|p| p.len()).sum::<usize>()));
        list
    })
}

/// Does `text` match the pattern? Then the inserted pieces.
fn capture(parts: &[&str], text: &str) -> Option<Vec<String>> {
    let (first, last) = (parts[0], parts[parts.len() - 1]);
    if !text.starts_with(first) || !text.ends_with(last) || text.len() < first.len() + last.len() {
        return None;
    }
    let mut rest = &text[first.len()..text.len() - last.len()];
    let mut out = Vec::new();
    for part in &parts[1..parts.len() - 1] {
        if part.is_empty() {
            return None;
        }
        let at = rest.find(part)?;
        out.push(rest[..at].to_string());
        rest = &rest[at + part.len()..];
    }
    out.push(rest.to_string());
    out.iter().all(|piece| !piece.is_empty()).then_some(out)
}

fn translate(text: &str, depth: u8) -> Option<String> {
    if let Some(hit) = dictionary().get(text) {
        return Some(hit.to_string());
    }
    if depth > 2 || !text.chars().any(|c| c.is_alphabetic()) {
        return None;
    }
    for (parts, english) in patterns() {
        if let Some(pieces) = capture(parts, text) {
            let pieces: Vec<String> =
                pieces.into_iter().map(|piece| translate(&piece, depth + 1).unwrap_or(piece)).collect();
            return Some(fill(english, &pieces));
        }
    }
    if text.contains(" · ") {
        let mut changed = false;
        let joined = text
            .split(" · ")
            .map(|part| match translate(part, depth + 1) {
                Some(hit) => {
                    changed = true;
                    hit
                }
                None => part.to_string(),
            })
            .collect::<Vec<_>>()
            .join(" · ");
        return changed.then_some(joined);
    }
    None
}

/// Fields with identifiers or inputs: never translate (comparisons, forms, returning to the service).
const KEEP: &[&str] = &[
    "action",
    "kind",
    "status",
    "state",
    "level",
    "outcome",
    "scope",
    "theme",
    "language",
    "csrf",
    "code",
    "slug",
    "mode",
    "origin",
    "link",
    "url",
    "tone",
    "name",
    "title",
    "description",
    "note",
    "reason",
    "email",
    "username",
    "login",
    "label",
    "display_name",
    "personnel_no",
    "technical",
    "target",
    "comment",
    "message",
    "body",
    "token",
    "file",
    "dept",
    "function",
    "location",
    "cost_center",
    "contract",
    "manager_text",
    "purpose",
    "area_name",
    "person_name",
    "account_name",
    "group_name",
    "contents",
    "ou",
    "department",
    "job_title",
    "parent",
    "company",
    "key",
    "keys",
    "role_name",
    "secret",
    "otpauth",
    "host",
    "version",
    "path",
    "identity",
    "sid",
    "hint",
    "what",
    "asset_label",
    "issued_by",
    "done_by",
    "created_by",
    "rule_depts",
    "rule_functions",
    "rule_locations",
    "rule_cost_centers",
    "rule_contracts",
    "manager_name",
    "sponsor_name",
    "owner_name",
    "delegate",
    "for_name",
    "why",
];

/// Translate the service's response (English only): all texts except identifiers and inputs.
pub fn tr_json(value: &mut serde_json::Value) {
    if is_english() {
        walk(value, None);
    }
}

fn walk(value: &mut serde_json::Value, key: Option<&str>) {
    match value {
        serde_json::Value::String(text) => {
            if key.is_some_and(|k| KEEP.contains(&k) || k.ends_with("_id") || k.ends_with("_slug")) {
                return;
            }
            if let Some(hit) = translate(text, 0) {
                *text = hit;
            }
        }
        serde_json::Value::Array(items) => items.iter_mut().for_each(|item| walk(item, key)),
        // Inputs and filter values (settings, saved views) stay as they are.
        serde_json::Value::Object(_) if matches!(key, Some("values" | "filters" | "secrets")) => {}
        serde_json::Value::Object(map) => map.iter_mut().for_each(|(k, v)| walk(v, Some(k.as_str()))),
        _ => {}
    }
}

/// Selected language: 'de' or 'en'.
pub fn lang() -> &'static str {
    if ENGLISH.load(Ordering::Relaxed) { "en" } else { "de" }
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

fn apply(code: &str) {
    ENGLISH.store(code == "en", Ordering::Relaxed);
    if let Some(root) = web_sys::window().and_then(|w| w.document()).and_then(|d| d.document_element()) {
        let _ = root.set_attribute("lang", lang());
    }
}

/// At start, before the first draw: stored choice, otherwise German only for a German browser language.
pub fn init() {
    let saved = crate::state::stored(KEY);
    let code = match saved.as_deref() {
        Some("de") => "de",
        Some("en") => "en",
        _ => {
            let browser = web_sys::window().and_then(|w| w.navigator().language()).unwrap_or_default();
            // German only for German browsers; empty or other languages get English.
            if browser.to_lowercase().starts_with("de") { "de" } else { "en" }
        }
    };
    apply(code);
}

/// Take over the account's language. Returns `true` if it changes (the page then reloads).
pub fn adopt(code: &str) -> bool {
    // Unknown codes fall back to English.
    let code = if code == "de" { "de" } else { "en" };
    crate::state::store(KEY, code);
    if code == lang() {
        return false;
    }
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
    true
}

/// Fixed text.
pub fn t(de: &'static str) -> &'static str {
    if !is_english() {
        return de;
    }
    dictionary().get(de).copied().unwrap_or(de)
}

/// Text only known at runtime (messages from the service, labels from data):
/// translated verbatim, via a pattern or piece by piece, otherwise unchanged.
pub fn tr(text: &str) -> String {
    if !is_english() {
        return text.to_string();
    }
    translate(text, 0).unwrap_or_else(|| text.to_string())
}

/// Extra line from server data: translate first, then replace ' · ' with ', ' (display only, not for export/log).
pub fn calm(text: &str) -> String {
    tr(text).replace(" · ", ", ")
}

/// Fill placeholders: `{}` in order, `{0}`, `{1}` ... targeted (for a different word order).
pub fn fill(template: &str, args: &[String]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0;
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start].replace("}}", "}"));
        let after = &rest[start + 1..];
        if let Some(stripped) = after.strip_prefix('{') {
            out.push('{');
            rest = stripped;
            continue;
        }
        match after.find('}') {
            Some(end) => {
                let inner = &after[..end];
                let index = if inner.is_empty() {
                    next += 1;
                    Some(next - 1)
                } else {
                    inner.parse::<usize>().ok()
                };
                match index.and_then(|i| args.get(i)) {
                    Some(arg) => out.push_str(arg),
                    None => {
                        out.push('{');
                        out.push_str(inner);
                        out.push('}');
                    }
                }
                rest = &after[end + 1..];
            }
            None => {
                out.push_str(&rest[start..]);
                rest = "";
            }
        }
    }
    out.push_str(&rest.replace("}}", "}"));
    out
}

/// Translated text with placeholders: `tf!("{} offen für dich", n)`.
#[macro_export]
macro_rules! tf {
    ($tpl:literal $(, $arg:expr)* $(,)?) => {
        {
            // Every argument becomes text; with a single one Clippy would consider `to_string` superfluous.
            #[allow(clippy::unnecessary_to_owned)]
            let args = [$(($arg).to_string()),*];
            $crate::i18n::fill($crate::i18n::t($tpl), &args)
        }
    };
}
