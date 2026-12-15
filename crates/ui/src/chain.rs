//! Display each approval step as a square on a line.
//!
//! Filled means approved (with initials), violet outline "it is your turn", plain outline "someone else's
//! turn", dashed "still pending", red "rejected". The last station "Effective" fills green once fulfilment is
//! done. For screen readers each station and its state is available as text; the nodes themselves are
//! decorative.

use leptos::prelude::*;
use model::dto::{RequestStatus, RequestView, Step};

use crate::i18n::{t, tr};

/// Initials from the first letters of up to two words.
fn initials(name: &str) -> String {
    name.split_whitespace().filter_map(|word| word.chars().next()).take(2).collect::<String>().to_uppercase()
}

fn short_name(stage: Step) -> &'static str {
    match stage {
        Step::Area => "Bereich",
        Step::Manager => "Vorgesetzte",
        Step::Owner => "Owner",
        Step::Second => "Zweite Person",
    }
}

struct Station {
    class_name: &'static str,
    mark: String,
    name: String,
    /// State in words, for screen readers and as a tooltip.
    state_text: String,
}

fn stations(r: &RequestView) -> Vec<Station> {
    let pending = r.status == RequestStatus::Open;
    let mut taken = false;
    let mut items = vec![Station {
        class_name: "fertig",
        mark: initials(&r.requested_by),
        name: t("Beantragt").into(),
        state_text: tf!("von {}", r.requested_by),
    }];
    for stage in &r.steps {
        let done = !stage.done_by.is_empty();
        // Short name below the node (single line); the full name is in the tooltip and for screen readers.
        let name = t(short_name(stage.step)).to_string();
        let (class_name, mark, state_text) = if done {
            ("fertig", initials(&stage.done_by), tf!("freigegeben von {}", stage.done_by))
        } else if r.status == RequestStatus::Approved {
            // Approved but without a name on the step (older requests, granted directly): show as done.
            ("fertig", "✓".to_string(), t("freigegeben").to_string())
        } else if pending && !taken {
            taken = true;
            if r.can_decide {
                ("jetzt", t("Du").to_string(), t("du bist dran").to_string())
            } else {
                ("dran", "…".to_string(), tr(&stage.label))
            }
        } else if r.status == RequestStatus::Rejected && !taken {
            taken = true;
            ("abgelehnt", "×".to_string(), t("abgelehnt").to_string())
        } else {
            ("offen", String::new(), t("offen").to_string())
        };
        let state_text = format!("{} – {}", t(stage.step.label()), state_text);
        items.push(Station { class_name, mark, name, state_text });
    }
    // Green only once fulfilled; approved with an open task is "someone else's turn" (IT).
    let (class_name, mark, state_text) = match (r.status, r.effective) {
        (RequestStatus::Approved, true) => ("fertig wirksam", "✓".to_string(), t("umgesetzt").to_string()),
        (RequestStatus::Approved, false) => {
            ("dran wirksam", "…".to_string(), t("genehmigt, Umsetzung läuft").to_string())
        }
        _ => ("offen wirksam", String::new(), t("noch nicht umgesetzt").to_string()),
    };
    items.push(Station { class_name, mark, name: t("Wirksam").into(), state_text });
    items
}

fn draw(items: Vec<Station>, compact: bool, plan: bool) -> AnyView {
    let class_name = match (compact, plan) {
        (true, _) => "kette kompakt",
        (false, true) => "kette plan",
        (false, false) => "kette",
    };
    view! {
        <ol class=class_name aria-label=t("Freigabekette")>
            {items.into_iter().map(|s| view! {
                <li class={format!("st {}", s.class_name)} title={format!("{}: {}", s.name, s.state_text)}>
                    <span class="kn" aria-hidden="true">{s.mark}</span>
                    <span class="nm" aria-hidden="true">{s.name.clone()}</span>
                    <span class="sr">{format!("{}: {}", s.name, s.state_text)}</span>
                </li>
            }).collect_view()}
        </ol>
    }
    .into_any()
}

/// Chain of a request with the state of each station.
pub fn approval_chain(r: &RequestView) -> AnyView {
    draw(stations(r), false, false)
}

/// The same chain without labels, for narrow table rows.
pub fn approval_chain_compact(r: &RequestView) -> AnyView {
    draw(stations(r), true, false)
}

/// Chain of a right or role in the catalogue: only the path, without state, stations numbered.
pub fn approval_chain_plan(stages: &[String]) -> AnyView {
    let items = stages
        .iter()
        .enumerate()
        .map(|(i, text)| {
            // Known steps short and on one line, everything else as delivered.
            let short = [Step::Area, Step::Manager, Step::Owner, Step::Second]
                .into_iter()
                .find(|s| s.label().eq_ignore_ascii_case(text))
                .map(short_name);
            let name = short.map(|k| t(k).to_string()).unwrap_or_else(|| tr(text));
            Station {
                class_name: "plan",
                mark: (i + 1).to_string(),
                name,
                state_text: format!("{}: {}", tf!("Schritt {}", i + 1), tr(text)),
            }
        })
        .collect();
    draw(items, false, true)
}

/// Access path as a chain in row form: groups in the order through which the account reaches the folder, the
/// account at the end. Same visual language as the approval chain (square nodes on a line), but with names
/// next to the nodes because group names are long. `verweigert` colours the path red.
pub fn path(stages: &[String], account: &str, right: &str, inherited: bool, denied: bool) -> AnyView {
    let text = {
        let mut segments: Vec<String> = stages.to_vec();
        segments.push(account.to_string());
        let mut s = segments.join(" → ");
        if inherited {
            s.push_str(&format!(" ({})", t("geerbt")));
        }
        format!("{s}: {right}")
    };
    let title = text.clone();
    view! {
        <span class={if denied { "fpath pfad verweigert" } else { "fpath pfad" }} title=title>
            <span class="sr">{text}</span>
            <span class="pfad-weg" aria-hidden="true">
                // The account is already shown on the left by the name; only the path to it is drawn.
                {stages.iter().map(|g| view! { <span class="pf"><i></i>{g.clone()}</span> }).collect_view()}
            </span>
            <span class="pfad-recht" aria-hidden="true">{right.to_string()}{inherited.then(|| format!(", {}", t("geerbt")))}</span>
        </span>
    }
    .into_any()
}
