// Accessibility check to WCAG 2.2 A/AA with axe-core: all main pages, dialogs and the
// login, each dark and light. Runs like the click test in the Playwright container against the
// test instance created by tools/test-stack.sh:
//   docker run --rm --network container:bt-test -v bt-test-data:/data:ro -v "${PWD}\tools:/t" -v "<output>:/out" `
//     -w /t mcr.microsoft.com/playwright:v1.49.1-noble sh -c "npm i --silent --no-save playwright@1.49.1 axe-core@4.10.2 && node a11y-check.mjs"
// Result: list of violations per page, /out/a11y.json; exit 1 on violations of the levels "serious" or "critical".
import { chromium } from "playwright";
import { readFileSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";

const require = createRequire(import.meta.url);
const axePath = require.resolve("axe-core/axe.min.js");
const BASE = process.env.PAKT_BASE || "http://localhost:8080";
const password = readFileSync("/data/initial-credentials.txt", "utf8").split("\n").map((l) => l.trim().split(/\s+/)).find((p) => p[0] === "admin")[1];
const rothPassword = readFileSync("/data/initial-credentials.txt", "utf8").split("\n").map((l) => l.trim().split(/\s+/)).find((p) => p[0] === "j.roth")[1];
const TAGS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];

const browser = await chromium.launch();
const findings = [];

async function audit(page, label) {
  await page.addScriptTag({ path: axePath });
  const result = await page.evaluate(async (tags) => {
    // eslint-disable-next-line no-undef
    const r = await axe.run(document, { runOnly: { type: "tag", values: tags }, resultTypes: ["violations"] });
    return r.violations.map((v) => ({ id: v.id, impact: v.impact, help: v.help, nodes: v.nodes.slice(0, 4).map((n) => n.target.join(" ") + " | " + (n.failureSummary || "").split("\n")[1]) , count: v.nodes.length }));
  }, TAGS);
  for (const v of result) findings.push({ page: label, ...v });
  console.log(`${label}: ${result.length ? result.map((v) => `${v.id} (${v.impact}, ${v.count})`).join(", ") : "ok"}`);
}

for (const scheme of ["dark", "light"]) {
  const setup = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: scheme, bypassCSP: true, locale: "de-DE", reducedMotion: "reduce" });
  const wizard = await setup.newPage();
  await wizard.goto(process.env.PAKT_SETUP || "http://bt-test-setup:8080");
  await wizard.waitForSelector("#setup-code");
  await audit(wizard, `${scheme} setup wizard`);
  await setup.close();
  // Pakt's strict CSP would block the injected check script; bypass it for this check only.
  const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: scheme, bypassCSP: true, locale: "de-DE", reducedMotion: "reduce" });
  const page = await context.newPage();
  await page.goto(`${BASE}/`);
  await page.waitForSelector("#login-user");
  await audit(page, `${scheme} login`);
  await page.fill("#login-user", "admin");
  await page.fill("#login-password", password);
  await page.click("button[type=submit]");
  await page.waitForSelector(".rg");
  // Set the appearance to match the colour scheme (the account remembers the choice).
  await page.evaluate(async (s) => {
    const csrf = (await (await fetch("/api/session")).json()).csrf;
    await fetch("/api/me/theme", { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify({ theme: s }) });
  }, scheme);
  const pages = ["uebersicht", "aufgaben", "personen", "rollen", "antraege", "katalog", "umsetzung", "ausstattung", "abgleich", "berichte",
    "verwaltung-konten", "verwaltung-gruppen", "verwaltung-bereiche", "verwaltung-katalog", "verwaltung-anbindungen",
    "verwaltung-checklisten", "verwaltung-import", "verwaltung-uebernahme", "verwaltung-einstellungen", "verwaltung-einrichtung", "verwaltung-betrieb", "verwaltung-bestaetigungen", "verwaltung-protokoll",
    "berichte?teil=rezertifizierung", "berichte?teil=kosten", "berichte?teil=protokoll", "datenschutz",
    "konto", "konto?teil=sicherheit", "konto?teil=darstellung"];
  for (const hash of pages) {
    await page.goto(`${BASE}/#${hash}`);
    await page.reload();
    await page.waitForTimeout(1300);
    await audit(page, `${scheme} ${hash}`);
  }
  await page.goto(`${BASE}/#umsetzung?auswahl=offen`);
  await page.reload();
  await page.waitForSelector("details.pgrp");
  await page.locator("details.pgrp:not([open]) .pgrp-facts").first().click();
  await audit(page, `${scheme} IT tasks, group open`);
  await page.goto(`${BASE}/#uebersicht`);
  await page.waitForSelector("#setup-more");
  await page.click("#setup-more");
  await audit(page, `${scheme} setup bar open`);
  const requests = await page.evaluate(async () => (await (await fetch("/api/requests")).json()));
  await page.goto(`${BASE}/#antrag${requests.find((r) => r.conflict && r.can_decide).id}`);
  await page.reload();
  await page.waitForSelector("#request-page .rq-compare");
  await audit(page, `${scheme} request page`);
  const persons = await page.evaluate(async () => (await (await fetch("/api/persons")).json()));
  await page.goto(`${BASE}/#person${persons.find((p) => p.name === "Anna Becker").id}`);
  await page.reload();
  await page.waitForTimeout(1300);
  await audit(page, `${scheme} person`);
  await page.goto(`${BASE}/#austritt${persons.find((p) => p.name === "Lea Hoffmann").id}`);
  await page.reload();
  await page.waitForSelector("#offboarding-page .ob-head");
  await audit(page, `${scheme} exit file`);
  // Filter bar: expanded box and set filters as chips.
  await page.goto(`${BASE}/#personen`);
  await page.reload();
  await page.waitForSelector(".fbar-toggle");
  await page.click(".fbar-toggle");
  await page.selectOption("#flt-kind", "external");
  await audit(page, `${scheme} people filter open`);
  await page.click(".fbar-done");
  await page.waitForSelector(".fbar-chip");
  await audit(page, `${scheme} people filter chips`);
  await page.goto(`${BASE}/#katalog`);
  await page.reload();
  await page.waitForSelector("#shop-person");
  await page.click("#shop-person");
  await page.waitForSelector("#shop-person-list [role=option]");
  await audit(page, `${scheme} person choice`);
  await page.locator(`#shop-person-list [data-person="${persons.find((p) => p.name === "Elif Kaya").id}"]`).click();
  await page.waitForSelector(".shop-pick");
  await page.locator(".shop-pick").first().click();
  await page.locator(".cat-more").first().click();
  await page.waitForTimeout(400);
  await audit(page, `${scheme} new request, categories`);
  await page.click("#cart-open");
  await page.waitForSelector("#cart-send:enabled");
  await page.waitForTimeout(300);
  await audit(page, `${scheme} request summary`);
  await page.click("#cart-send");
  await page.waitForSelector(".field-fault");
  await audit(page, `${scheme} request summary with faults`);
  await page.click("#cart-back");
  for (const view of ["kacheln", "tabelle"]) {
    await page.click("#shop-view");
    if (view === "kacheln") await audit(page, `${scheme} view menu`);
    await page.click(`.shop-view[data-value=${view}]`);
    if (view === "kacheln") await page.locator(".shop-more summary").first().click();
    await page.waitForTimeout(300);
    await audit(page, `${scheme} new request, ${view}`);
  }
  await page.goto(`${BASE}/#abgleich`);
  await page.reload();
  await page.waitForTimeout(900);
  await page.locator(".pp-tab", { hasText: "Ordner" }).click();
  await page.waitForSelector(".ft-row");
  await page.locator(".ft-name", { hasText: "Vertrieb" }).first().click();
  await page.waitForTimeout(900);
  await audit(page, `${scheme} folders`);
  const reviews = await page.evaluate(async () => (await (await fetch("/api/reviews")).json()));
  if (reviews.length) {
    await page.goto(`${BASE}/#pruefung${reviews[0].id}`);
    await page.reload();
    await page.waitForTimeout(900);
    await audit(page, `${scheme} recertification`);
  }
  await page.goto(`${BASE}/#verwaltung-einrichtung`);
  await page.reload();
  await page.waitForSelector("#selfcheck-run");
  await page.click("#selfcheck-run");
  await page.waitForSelector("#selfcheck .health .list-row", { timeout: 30000 });
  // The click scrolls the page; whatever then happens to lie under the fixed header bar was counted by axe
  // as covered. The whole document is checked, i.e. from the top.
  await page.evaluate(() => window.scrollTo(0, 0));
  await audit(page, `${scheme} self-check`);
  await page.goto(`${BASE}/#verwaltung-katalog`);
  await page.reload();
  await page.waitForSelector("#catalog-standard");
  await page.click("#catalog-standard");
  await page.waitForSelector("#standard-dialog");
  await page.locator("#standard-dialog summary.kind-h").first().click();
  await page.waitForTimeout(300);
  await audit(page, `${scheme} standard package`);
  await page.keyboard.press("?");
  await page.waitForSelector("#glossary");
  await page.waitForTimeout(400);
  await audit(page, `${scheme} terms`);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Control+k");
  await page.waitForTimeout(400);
  await audit(page, `${scheme} search`);
  await context.close();

  // My team as a pure manager: list, side window and dialogs (only open, send nothing).
  const teamContext = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: scheme, bypassCSP: true, locale: "de-DE", reducedMotion: "reduce" });
  const team = await teamContext.newPage();
  await team.goto(`${BASE}/`);
  await team.waitForSelector("#login-user");
  await team.fill("#login-user", "j.roth");
  await team.fill("#login-password", rothPassword);
  await team.click("button[type=submit]");
  await team.waitForSelector("#team-page");
  await team.evaluate(async (s) => {
    const csrf = (await (await fetch("/api/session")).json()).csrf;
    await fetch("/api/me/theme", { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify({ theme: s }) });
  }, scheme);
  await team.reload();
  await team.waitForSelector(".team-row");
  await audit(team, `${scheme} team`);
  await team.locator(".team-name").first().click();
  await team.waitForSelector(".drawer .team-grant");
  await audit(team, `${scheme} team person`);
  await team.keyboard.press("Escape");
  await team.click("#team-new");
  await team.waitForSelector(".tn-question");
  await audit(team, `${scheme} team entry`);
  await team.locator("#team-new-dialog details.kind-grp summary").first().click();
  await team.waitForSelector("#team-new-dialog details.kind-grp[open] .kind-item");
  await audit(team, `${scheme} team entry rights`);
  await team.keyboard.press("Escape");
  await team.locator(".team-exit").first().click();
  await team.waitForSelector("#team-exit-dialog");
  await audit(team, `${scheme} team exit`);
  await teamContext.close();
}
await browser.close();
writeFileSync("/out/a11y.json", JSON.stringify(findings, null, 2));
const severe = findings.filter((f) => f.impact === "serious" || f.impact === "critical");
console.log(`\n${findings.length} violations, ${severe.length} of them severe (serious/critical)`);
process.exit(severe.length ? 1 : 0);
