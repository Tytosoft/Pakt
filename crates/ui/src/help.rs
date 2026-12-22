//! Help behind the "?" at the top right or the "?" key: at the top, what the current page is about; below,
//! the glossary and the keyboard shortcuts.

use leptos::prelude::*;

use crate::i18n::t;
use crate::state::{Page, use_app};
use crate::widgets::Icon;

/// What the page is about, for the 'On this page' section of the help.
pub fn page_help(page: Page) -> Option<&'static str> {
    Some(match page {
        Page::Overview => {
            "Der Überblick über alles, was ansteht. Ein Klick auf eine Zahl öffnet die passende Liste, offene Anträge lassen sich direkt genehmigen oder ablehnen. „Filter“ und der Zeitraum oben gelten für alle Kacheln; „Anpassen“ ordnet die Kacheln neu und blendet sie ein oder aus."
        }
        Page::Work => {
            "Alles, was auf dich wartet, auf einer Seite: Freigaben, Rezertifizierungen, IT-Aufgaben, Checklistenpunkte, bald endende Rechte deiner Leute und Rückgaben. Die Zahl steht auch in der Navigation."
        }
        Page::People => {
            "Jede Person gehört zu einem Bereich. Auf ihrer Seite stehen Rechte und Rollen mit der „Warum?“-Kette. Was du hier tun darfst, hängt von deiner Stufe im Bereich ab: Sehen, Anfragen oder Verwalten."
        }
        Page::Roles => {
            "Eine Rolle bündelt Rechte. Mit einer Regel bekommt sie jede passende Person automatisch, z. B. alle aus der Abteilung Vertrieb. Der Owner bestätigt regelmäßig, dass Inhalt und Regel stimmen."
        }
        Page::Requests => {
            "Ein Antrag durchläuft eine Freigabekette: Verwalten im Bereich, je nach Recht Vorgesetzte und Owner, bei hohem Risiko eine zweite Person. Über eigene Anträge entscheidet immer jemand anderes."
        }
        Page::Shop => {
            "Wähle, für wen du etwas beantragst. Du siehst, was die Person hat, was im Team üblich ist und wer freigibt. Unter „Zum Antrag“ steht, was du ausgewählt hast; widersprechen sich zwei Rechte, wählst du vor dem Absenden, was bleibt."
        }
        Page::Tasks => {
            "Genehmigte Änderungen werden hier zur IT-Aufgabe: für eine Kontogruppe in Pakt, als Ticket oder automatisch über den Agenten. Ein Recht gilt erst, wenn seine IT-Aufgabe erledigt ist."
        }
        Page::Equipment => {
            "Checklisten für Ein- und Austritte entstehen aus Vorlagen von selbst. Schlüssel, Karten und Geräte gibst du hier aus; beim Austritt kommt die Rückgabe auf die Checkliste."
        }
        Page::Sync => {
            "Hier prüfst du, ob die Systeme zu Pakt passen. Soll gegen Ist: Was steht in Pakt, was meldet der Agent aus AD, Entra ID, Dateiservern und Exchange? Abweichungen übernimmst du, lässt sie entfernen oder behältst sie als Ausnahme."
        }
        Page::Reports => {
            "Nachweise für Audits: Funktionstrennung, ablaufende Rechte, Rezertifizierungen, Kosten, das Protokoll mit Hash-Kette und der Prüfbericht als PDF."
        }
        Page::Team => {
            "Hier stehen die Personen, bei denen du als Führungskraft eingetragen bist. Eintritt melden: Daten, Ausstattung und Rechte in einem Formular. Austritt melden: Die IT bekommt sofort ihre Liste, du siehst den Fortschritt. Rechte beantragst du an der Person; „Nicht mehr nötig“ wird ein Antrag auf Entzug."
        }
        Page::Admin(_) => {
            "Konten, Kontogruppen mit 2FA- oder Passkey-Pflicht, Bereiche, Rechtekatalog, Anbindungen und Betrieb. Kritische Schritte fragen noch einmal nach, manche bestätigt ein zweiter Administrator."
        }
        _ => return None,
    })
}

const TERMS: [(&str, &str); 20] = [
    (
        "Bereich",
        "Firma, Tochterfirma oder Abteilung im Baum. Personen gehören zu genau einem Bereich; Stufen gelten für den Bereich und alles darunter.",
    ),
    (
        "Stufe",
        "Was ein Konto in einem Bereich darf: Sehen (lesen), Anfragen (Anträge stellen, Stammdaten pflegen) oder Verwalten (direkt ändern, genehmigen).",
    ),
    (
        "Zusatzstufe",
        "Eine einzelne Aufgabe ohne die übrigen Seiten, z. B. nur Berichte, nur Rezertifizieren, Datenschutz oder Protokoll lesen.",
    ),
    ("Recht", "Ein Eintrag im Rechtekatalog, z. B. eine AD-Gruppe oder ein Ordner, mit Zielsystem, Risiko und Owner."),
    (
        "Rolle und Regel",
        "Eine Rolle bündelt Rechte. Ihre Regel ordnet sie automatisch allen passenden Personen zu (Bereich, Abteilung, Funktion …).",
    ),
    (
        "Owner",
        "Verantwortlich für ein Recht oder eine Rolle: gibt Anträge frei und bestätigt bei der Rezertifizierung, dass alles noch stimmt.",
    ),
    (
        "Freigabekette",
        "Die Schritte, die ein Antrag braucht: Verwalten im Bereich, Vorgesetzte, Owner, bei hohem Risiko eine zweite Person.",
    ),
    (
        "Funktionstrennung",
        "Zwei Rechte, die niemand zugleich haben soll (z. B. bestellen und freigeben). Erlaubt nur als bewusste, protokollierte Ausnahme.",
    ),
    (
        "Befristung",
        "Ein Recht gilt bis zu einem Datum und wird danach von selbst entzogen. Privilegierte Rechte gelten nur stundenweise.",
    ),
    (
        "Rezertifizierung",
        "Regelmäßige Prüfung, ob direkt vergebene Rechte und von Hand zugeordnete Rollen noch nötig sind: behalten oder entziehen.",
    ),
    (
        "IT-Aufgabe",
        "Der Schritt im Zielsystem (AD, Entra ID, Dateiserver, Exchange), der aus einer genehmigten Änderung folgt. Ein Recht gilt erst als wirksam, wenn die IT-Aufgabe erledigt ist.",
    ),
    (
        "Antragsübersicht",
        "Zeigt unter „Neuer Antrag“, welche Rechte und Rollen du für eine Person ausgewählt hast; abgeschickt wird ein Antrag mit mehreren Positionen, auf Wunsch mit Abgaben.",
    ),
    (
        "Empfehlung",
        "Vorschlag in der Rezertifizierung aus der Nutzung im Zielsystem: lange ungenutzt entziehen, kürzlich genutzt behalten. Entscheiden tut immer ein Mensch.",
    ),
    ("Zugriffspfad", "Der Weg, über den jemand auf einen Ordner kommt, z. B. Ordnergruppe → Abteilungsgruppe → Konto."),
    (
        "Ansicht",
        "Gespeicherte Filter einer Liste. Geteilt sieht sie jeder mit den eigenen Rechten, die Daten selbst werden nicht geteilt.",
    ),
    (
        "Abgleich (Soll und Ist)",
        "Soll ist, was in Pakt steht; Ist, was der Agent aus den Zielsystemen meldet. Unterschiede heißen Abweichungen.",
    ),
    (
        "Agent",
        "Ein Skript im Firmennetz, das die Zielsysteme liest und auf Wunsch genehmigte Änderungen umsetzt. Pakt verbindet sich nie ins Firmennetz.",
    ),
    (
        "Vier-Augen-Prinzip",
        "Niemand entscheidet über eigene Anträge oder Rechte. In der Verwaltung bestätigt ein zweiter Administrator heikle Änderungen.",
    ),
    (
        "Erneut bestätigen",
        "Vor kritischen Schritten fragt Pakt noch einmal nach Passkey oder Code, auch mitten in einer Sitzung.",
    ),
    (
        "Protokoll und Anker",
        "Jeder Eintrag trägt den Hash seines Vorgängers. Der tägliche Anker liegt außerhalb von Pakt und macht spätere Änderungen sichtbar.",
    ),
];

/// Help as a dialog: the current page, the glossary, the keyboard.
#[component]
pub fn Glossary() -> impl IntoView {
    let st = use_app();
    view! {
        <Show when=move || st.help.get()>
            <div class="pal-backdrop" on:click=move |_| st.help.set(false)>
                <div id="glossary" class="dialog glossary" role="dialog" aria-modal="true" aria-labelledby="glossary-title" on:click=|ev| ev.stop_propagation()
                    on:keydown=move |ev| if ev.key() == "Escape" { st.help.set(false); }>
                    <h3 id="glossary-title"><Icon name="help"/>{t("Hilfe")}</h3>
                    {move || page_help(st.page.get().section()).map(|text| view! {
                        <section id="help-page" class="help-page" aria-labelledby="help-page-title">
                            <h4 id="help-page-title">{t("Auf dieser Seite")}</h4>
                            <p>{t(text)}</p>
                        </section>
                    })}
                    <h4>{t("Begriffe in Pakt")}</h4>
                    <dl class="terms">
                        {TERMS.iter().map(|(term, text)| view! { <dt>{t(term)}</dt><dd>{t(text)}</dd> }).collect_view()}
                    </dl>
                    <h4>{t("Tastatur")}</h4>
                    <dl class="keys">
                        <dt><kbd>{t("Strg K")}</kbd></dt><dd>{t("Person, Seite oder Bereich suchen")}</dd>
                        <dt><kbd>"1"</kbd>" – "<kbd>"9"</kbd></dt><dd>{t("Zwischen den Bereichen wechseln")}</dd>
                        <dt><kbd>"0"</kbd></dt><dd>{t("Verwaltung öffnen")}</dd>
                        <dt><kbd>"?"</kbd></dt><dd>{t("Diese Hilfe öffnen")}</dd>
                        <dt><kbd>"↑"</kbd><kbd>"↓"</kbd></dt><dd>{t("In Menüs und Listen wählen")}</dd>
                        <dt><kbd>"Esc"</kbd></dt><dd>{t("Dialog schließen")}</dd>
                    </dl>
                    <h4>{t("Auf der Übersicht")}</h4>
                    <dl class="keys">
                        <dt><kbd>"d"</kbd><kbd>"r"</kbd></dt><dd>{t("Aktualisieren")}</dd>
                        <dt><kbd>"t"</kbd><kbd>"←"</kbd><kbd>"→"</kbd></dt><dd>{t("Zeitraum verschieben")}</dd>
                        <dt><kbd>"v"</kbd></dt><dd>{t("Kachel groß ansehen")}</dd>
                        <dt><kbd>"j"</kbd><kbd>"k"</kbd></dt><dd>{t("Antrag wählen")}</dd>
                        <dt><kbd>{t("Enter")}</kbd></dt><dd>{t("Inspektor öffnen")}</dd>
                        <dt><kbd>"a"</kbd></dt><dd>{t("Antrag genehmigen")}</dd>
                        <dt><kbd>"r"</kbd></dt><dd>{t("Antrag ablehnen")}</dd>
                        <dt><kbd>"c"</kbd></dt><dd>{t("Rückfrage im Inspektor schreiben")}</dd>
                        <dt><kbd>{t("Esc")}</kbd></dt><dd>{t("Zurück zur Übersicht")}</dd>
                    </dl>
                    <div class="btns">
                        <button id="glossary-close" class="btn pri" autofocus on:click=move |_| st.help.set(false)>{t("Schließen")}</button>
                    </div>
                </div>
            </div>
        </Show>
    }
}
