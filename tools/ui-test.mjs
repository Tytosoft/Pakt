// Click test of the UI against a fresh test instance (tools/test-stack.sh).
// Runs in the Playwright container in the network of the Pakt container so that the page is
// reachable at localhost (passkeys need a secure context):
//   docker run --rm --network container:bt-test -v bt-test-data:/data:ro -v bt-test-setup-data:/setup:ro -v "${PWD}\tools:/t" -v "<output>:/out" `
//     -w /t mcr.microsoft.com/playwright:v1.49.1-noble sh -c "npm i --silent --no-save playwright@1.49.1 && node ui-test.mjs"
// Sets up two-factor login for the accounts via the UI; screenshots end up in /out.
import { chromium } from "playwright";
import { createHmac } from "node:crypto";
import { readFileSync } from "node:fs";

const BASE = process.env.PAKT_BASE || "http://localhost:8080";
// Installed version (tools/check.sh passes it along); the feed substitute reports X.(Y+2).0-rc.1 as preview.
const INSTALLED = process.env.PAKT_VERSION || "1.0.0";
const [MAJOR, MINOR] = INSTALLED.split("-")[0].split(".").map(Number);
const PREVIEW = `${MAJOR}.${MINOR + 2}.0-rc.1`;
const KINDS = ["Microsoft-Lizenzen", "Teams und Gruppen", "Postfächer und Verteiler", "Ordnerberechtigungen", "Anwendungen", "Fernzugriff", "Sonstiges"];
const creds = Object.fromEntries(
  readFileSync("/data/initial-credentials.txt", "utf8")
    .split("\n")
    .map((line) => line.trim().split(/\s+/))
    .filter((parts) => parts.length >= 2 && /^[a-z.]+$/.test(parts[0]))
    .map((parts) => [parts[0], parts[1]]),
);

// Date in `days` days: as the date field expects it and as Pakt shows it.
const isoIn = (days) => new Date(Date.now() + days * 86400000).toISOString().slice(0, 10);
const shownIn = (days) => isoIn(days).split("-").reverse().join(".");

let passed = 0;
const failed = [];
// Last step before a console error, so that an error without a stack can be attributed to a place.
let lastStep = "Start";
const where = (page) => `${new URL(page.url()).hash || "/"} after '${lastStep}'`;
// Status must not rely on colour alone: coloured tags carry a symbol, lamps a name, no bare coloured dots.
async function colourOnly(page) {
  return page.evaluate(() => {
    const found = [];
    for (const el of document.querySelectorAll(".tag.ok, .tag.warn, .tag.bad")) {
      if (el.querySelector(".ico")) continue;
      const before = getComputedStyle(el, "::before");
      const mask = before.maskImage || before.webkitMaskImage;
      if (!mask || mask === "none") found.push(el.textContent.trim());
    }
    for (const el of document.querySelectorAll(".dot")) found.push(`dot: ${el.title || el.parentElement.textContent.trim()}`);
    for (const el of document.querySelectorAll(".lamp, .rg-lamp")) {
      // A lamp needs a name, unless the text right next to it already says the state (legend, sidebar).
      const named = el.getAttribute("aria-label") || (el.getAttribute("aria-hidden") === "true" && el.parentElement.textContent.trim());
      if (!el.closest(".legend") && !named) found.push(`lamp without a name in ${el.parentElement.className}`);
    }
    return found;
  });
}
function check(label, ok, detail = "") {
  lastStep = label;
  if (ok) {
    passed++;
    console.log(`  ok   ${label}`);
  } else {
    failed.push(label);
    console.log(`  FAIL ${label} ${detail}`);
  }
}

function totp(secret) {
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
  let bits = "";
  for (const c of secret.replace(/\s/g, "").toUpperCase()) bits += alphabet.indexOf(c).toString(2).padStart(5, "0");
  const bytes = Buffer.from(bits.match(/.{8}/g).map((b) => parseInt(b, 2)));
  const step = Buffer.alloc(8);
  step.writeBigUInt64BE(BigInt(Math.floor(Date.now() / 30000)));
  const digest = createHmac("sha1", bytes).update(step).digest();
  const pos = digest[digest.length - 1] & 15;
  return String((digest.readUInt32BE(pos) & 0x7fffffff) % 1000000).padStart(6, "0");
}

const browser = await chromium.launch();
const problems = [];

/// Logs in. `setup`: the account must set up two-factor login now (group with requirement).
async function session(user, setup = true) {
  const context = await browser.newContext({ viewport: { width: 1440, height: 1000 }, locale: "de-DE", colorScheme: "dark" });
  const page = await context.newPage();
  // Over HTTP with hostnames the browser ignores COOP; that is only so in the test environment.
  page.on("console", (msg) => {
    // The tests provoke 409 on purpose (e.g. self-lockout); the browser reports that as an error.
    // The unknown request #antrag999999 answers 404 on purpose.
    const expected404 = msg.text().includes("status of 404") && page.url().includes("#antrag999999");
    if (msg.type() === "error" && !msg.text().includes("Cross-Origin-Opener-Policy header has been ignored") && !msg.text().includes("status of 409") && !expected404) {
      problems.push(`${user} (${where(page)}): ${msg.text()}`);
    }
  });
  page.on("pageerror", (err) => problems.push(`${user} (${where(page)}): ${err.message}`));
  await page.goto(`${BASE}/#uebersicht`);
  await page.fill("#login-user", user);
  await page.fill("#login-password", creds[user]);
  await page.click("button[type=submit]");
  if (setup) {
    const secret = page.locator("code.secret");
    await secret.waitFor({ timeout: 15000 });
    await page.fill("#setup-code", totp(await secret.innerText()));
    await page.click("button[type=submit]");
    await page.click("text=Notiert, weiter");
  }
  await page.waitForSelector(".rg", { timeout: 15000 });
  return page;
}

async function go(page, hash) {
  // The UI reads the address on loading; a pure hash change does not reload.
  await page.goto(`${BASE}/#${hash}`);
  await page.reload();
  await page.waitForTimeout(900);
}

/// Expands the list's filter box (the bar otherwise shows only search, segment and the button 'Filter').
async function openFilters(page) {
  if ((await page.locator(".fbar-panel:not([hidden])").count()) === 0) await page.click(".fbar-toggle");
}

async function pick(page, selector, pattern) {
  const value = await page.locator(`${selector} option`).filter({ hasText: pattern }).first().getAttribute("value");
  await page.selectOption(selector, value);
}

/// New request: choose for whom, by a part of the name or by the person's number in the database.
async function choosePerson(page, who) {
  const id = typeof who === "number" ? who : await page.evaluate(async (name) => (await (await fetch("/api/persons")).json()).find((p) => p.name === name).id, who);
  await page.click("#shop-person");
  await page.locator(`#shop-person-list [data-person="${id}"]`).click();
}
const chosenPerson = (page) => page.locator("#shop-person").getAttribute("data-person");

/// Waits for a message with this text and for the page to be reloaded afterwards.
async function expectToast(page, text) {
  try {
    await page.locator(".toast", { hasText: text }).waitFor({ timeout: 8000 });
    await page.waitForTimeout(1200);
    return [true, ""];
  } catch {
    const current = page.locator(".toast");
    return [false, (await current.count()) ? await current.innerText() : "keine Meldung"];
  }
}

/// New request: switch between categories, tiles and table.
async function shopView(page, value) {
  await page.click("#shop-view");
  await page.click(`.shop-view[data-value=${value}]`);
}
async function openCart(page) {
  if (!(await page.locator("#cart").count())) await page.click("#cart-open");
  await page.waitForSelector("#cart");
}
/// Entry of a category by its title; the category is opened if necessary.
async function entry(page, group, title) {
  const head = page.locator(`.cat-group[data-group=${group}] .cat-head`);
  if ((await head.getAttribute("aria-expanded")) !== "true") await head.click();
  return page.locator(".cat-row", { hasText: title });
}
const focused = (page) => page.evaluate(() => document.activeElement?.id || document.activeElement?.className || "");

const navItem = (page, label) => page.locator(".rg-nav-item", { has: page.locator(".rg-nav-l", { hasText: new RegExp(`^${label}$`) }) });
const scrolled = (page) => page.evaluate(() => window.scrollY);

/// The sign-in page puts the cursor into the first field one frame after it appears. On a slow computer that comes late;
/// whoever is already typing the password must not end up in the readable field for the user name.
async function checkSignInFocus() {
  const context = await browser.newContext({ locale: "de-DE" });
  const page = await context.newPage();
  await page.addInitScript(() => {
    const original = window.requestAnimationFrame.bind(window);
    window.requestAnimationFrame = (callback) => setTimeout(() => original(callback), 400);
  });
  await page.goto(`${BASE}/`);
  await page.waitForSelector("#login-user");
  await page.focus("#login-password");
  await page.waitForTimeout(1000);
  check("sign-in: a late cursor does not leave the password field", (await focused(page)) === "login-password", await focused(page));
  await page.reload();
  await page.waitForFunction(() => document.activeElement?.id === "login-user", null, { timeout: 5000 }).catch(() => {});
  check("sign-in: the cursor starts in the user name", (await focused(page)) === "login-user", await focused(page));
  await context.close();
}

async function checkNavigationAndSetup(page) {
  await go(page, "uebersicht");
  await page.waitForSelector("#setup-card");
  const requestsNav = navItem(page, "Anträge");
  await requestsNav.hover();
  await page.waitForTimeout(250);
  check("navigation: the counter stays visible on hover", (await requestsNav.locator("em").evaluate((el) => getComputedStyle(el).visibility)) === "visible" && (await requestsNav.locator("kbd").count()) === 0);
  check("navigation: the shortcut is in the tooltip", (await requestsNav.getAttribute("title")) === "Anträge (Taste 5)" && (await requestsNav.getAttribute("aria-keyshortcuts")) === "5", await requestsNav.getAttribute("title"));
  check("navigation: no shortcut, no hint", (await navItem(page, "Neuer Antrag").getAttribute("title")) === "Neuer Antrag");

  const setup = page.locator("#setup-card");
  check("setup: a slim bar once people and rights exist", (await setup.boundingBox()).height <= 64 && (await page.locator("#setup-more").getAttribute("aria-expanded")) === "false", JSON.stringify(await setup.boundingBox()));
  const urgent = await setup.locator(".setup-sec").allInnerTexts();
  check("setup: open security measures are named in the bar", urgent.length >= 1 && urgent.some((x) => x.includes("Zwei-Faktor")), urgent.join(", "));
  await page.click("#setup-more");
  check("setup: unfolds to all open steps", (await page.locator("#setup-open li").count()) > urgent.length && (await page.locator("#setup-more").getAttribute("aria-expanded")) === "true");
  check("setup: from the unfolded bar to the page with all steps", (await page.locator("#setup-open button", { hasText: "Alle Schritte" }).count()) === 1);
  await page.click("#setup-more");
}

/// One keyboard for all menus.
async function checkMenuKeys(page) {
  const size = page.viewportSize();
  for (const [hash, name, trigger] of [["uebersicht", "company", "#firm-switch"], ["antraege", "export", ".fbar .amenu-btn"], ["katalog", "view", "#shop-view"]]) {
    await go(page, hash);
    if (hash === "katalog") await choosePerson(page, "Elif Kaya");
    await page.waitForSelector(trigger);
    await page.setViewportSize({ width: 1440, height: 500 });
    const items = page.locator("[role=menu] [role^=menuitem]:not(:disabled)");
    const at = async () => items.evaluateAll((list) => list.indexOf(document.activeElement));
    await page.locator(trigger).first().focus();
    const before = await scrolled(page);
    const seen = [];
    for (const key of ["ArrowDown", "ArrowDown", "End", "ArrowDown", "ArrowUp", "Home"]) {
      await page.keyboard.press(key);
      await page.waitForTimeout(80);
      seen.push(await at());
    }
    const last = (await items.count()) - 1;
    check(`${name} menu: arrow keys, Home and End`, last >= 1 && seen.join() === [0, 1, last, 0, last, 0].join(), seen.join());
    check(`${name} menu: the page does not scroll along`, (await scrolled(page)) === before);
    await page.keyboard.press("Escape");
    await page.waitForTimeout(80);
    check(`${name} menu: Esc closes and returns to the button`, (await items.count()) === 0 && await page.locator(trigger).first().evaluate((el) => el === document.activeElement));
    await page.keyboard.press("Enter");
    await page.waitForTimeout(80);
    check(`${name} menu: opened by keyboard, focus on the first entry`, (await at()) === 0, String(await at()));
    await page.keyboard.press("Tab");
    await page.waitForTimeout(80);
    check(`${name} menu: Tab leaves and closes`, (await items.count()) === 0);
    await page.setViewportSize(size);
  }
}

/// Choosing a person by typing.
async function checkPersonChoice(page) {
  await go(page, "katalog");
  const person = page.locator("#shop-person");
  const options = page.locator("#shop-person-list [role=option]");
  check("person choice: a labelled combobox", (await person.getAttribute("role")) === "combobox" && (await page.getByRole("combobox", { name: "Für wen" }).count()) === 1);
  await person.focus();
  await page.keyboard.type("weber");
  check("person choice: name finds the person, with number and area", (await options.count()) === 1 && /Jonas Weber[\s\S]*P-\d+ · /.test(await options.first().innerText()), (await options.allInnerTexts()).join(" | "));
  const number = (await options.first().innerText()).match(/P-\d+/)[0];
  await person.fill(number);
  check("person choice: personnel number finds the person", (await options.count()) === 1 && (await options.first().innerText()).includes("Jonas Weber"));
  await person.fill("gibtesnicht");
  check("person choice: says when nobody matches", (await options.count()) === 0 && (await page.locator("#shop-person-list").innerText()).includes("Niemand gefunden"));
  await page.keyboard.press("Escape");
  check("person choice: Esc restores what was chosen", (await options.count()) === 0 && (await person.inputValue()).startsWith("Elif Kaya"), await person.inputValue());
  await person.fill("weber");
  await page.keyboard.press("ArrowDown");
  check("person choice: the marked entry is announced", !!(await person.getAttribute("aria-activedescendant")) && (await page.locator(`#${await person.getAttribute("aria-activedescendant")}`).getAttribute("aria-selected")) !== null);
  await page.keyboard.press("Enter");
  await page.waitForSelector(".cat-row");
  check("person choice: Enter chooses", (await person.inputValue()).startsWith("Jonas Weber") && (await options.count()) === 0, await person.inputValue());
}

/// The draft belongs to the person, not to the page.
async function checkDraft(page) {
  await go(page, "katalog");
  await choosePerson(page, "Elif Kaya");
  await page.waitForSelector(".shop-pick");
  await page.locator(".shop-pick").first().click();
  await openCart(page);
  await page.fill("#cart-reason", "Entwurf bleibt erhalten");
  await page.click("#cart-close");
  await navItem(page, "Personen").click();
  await page.waitForSelector("#inhalt h1");
  await navItem(page, "Neuer Antrag").click();
  await page.waitForSelector(".shop-pick.on");
  check("draft: after a page change the window is closed", (await page.locator("#cart").count()) === 0);
  await openCart(page);
  check("draft: the reason survives a page change", (await page.inputValue("#cart-reason")) === "Entwurf bleibt erhalten", await page.inputValue("#cart-reason"));
  check("draft: the input is not stored in the browser", !(await page.evaluate(() => JSON.stringify({ ...sessionStorage, ...localStorage }))).includes("Entwurf bleibt"));
  await page.click("#cart-close");
  await choosePerson(page, "Jonas Weber");
  await page.waitForSelector(".shop-pick");
  await page.locator(".shop-pick").first().click();
  await openCart(page);
  check("draft: another person starts empty", (await page.inputValue("#cart-reason")) === "");
  await page.click("#cart-close");
}

/// Title, person and "Zum Antrag" stay in view, and nothing focused disappears below them.
async function checkRequestHead(page) {
  const size = page.viewportSize();
  await go(page, "katalog");
  await choosePerson(page, "Jonas Weber");
  await shopView(page, "tabelle");
  await page.setViewportSize({ width: 1024, height: 600 });
  await page.evaluate(() => window.scrollTo(0, 500));
  await page.waitForTimeout(150);
  const bar = await page.locator(".shop-page .pg-head").boundingBox();
  const inBar = await page.evaluate(() => ["shop-person", "cart-open"].every((id) => { const box = document.getElementById(id).getBoundingClientRect(); return box.top >= 47 && box.bottom <= 130; }));
  check("new request: head with person and button stays in view", (await scrolled(page)) > 100 && inBar && bar.y >= 46 && bar.y <= 50 && bar.height <= 72, JSON.stringify(bar));
  await page.locator(".shop-table .shop-pick").last().focus();
  let hidden = 0;
  for (let i = 0; i < 14; i++) {
    await page.keyboard.press("Shift+Tab");
    hidden += await page.evaluate((edge) => { const el = document.activeElement; return el.closest(".pg-head, .rg-top, .rg-side") || el.getBoundingClientRect().top >= edge ? 0 : 1; }, bar.y + bar.height);
  }
  check("new request: keyboard focus never hides below the head", hidden === 0, String(hidden));
  await page.setViewportSize(size);
  await page.evaluate(() => sessionStorage.clear());
}

/// IT tasks: the person once, in the head of the group.
async function checkTaskList(page) {
  await go(page, "umsetzung");
  await page.locator(".seg-btn", { hasText: "Alle offenen" }).click();
  await page.waitForSelector("details.pgrp");
  const jonas = page.locator("details.pgrp", { hasText: "Jonas Weber" });
  if ((await jonas.getAttribute("open")) === null) await jonas.locator(".pgrp-facts").click();
  check("IT tasks: person with number and e-mail in the head", /P-\d+ · \S+@/.test(await jonas.locator("summary").innerText()), await jonas.locator("summary").innerText());
  check("IT tasks: rows do not repeat the person", (await jonas.locator(".list-row").count()) >= 1 && !(await jonas.locator(".list.tasks").innerText()).includes("Jonas Weber"));
  check("IT tasks: columns are named", (await jonas.locator(".task-head > span").allInnerTexts()).join("|") === "Aufgabe und Ziel|Zielkonto|Status|Aktionen");
  const subtitle = async () => {
    const text = await page.locator(".pg-sub").innerText();
    const rows = await page.locator(".list.tasks .list-row").count();
    const people = await page.locator("details.pgrp").count();
    const said = text.match(/^(\d+) offene Aufgaben? für (\d+) Person/);
    return [!!said && Number(said[1]) === rows && Number(said[2]) === people && text.includes("Ein Recht wird wirksam"), `${text} / ${rows} / ${people}`];
  };
  check("IT tasks: subtitle counts what is listed", ...(await subtitle()));
  await page.fill("#task-search", "Jonas");
  await page.waitForTimeout(200);
  check("IT tasks: subtitle follows the filter", ...(await subtitle()));
  await page.locator(".pgrp-item", { has: jonas }).locator(".pgrp-person").click();
  await page.waitForSelector(".pp-name h1");
  check("IT tasks: the link in the head opens the person", (await page.locator(".pp-name h1").innerText()).includes("Jonas Weber"));
}

/// Back from a review: the same group is open, at the same place.
async function checkWayBack(page) {
  const size = page.viewportSize();
  await go(page, "aufgaben");
  await page.setViewportSize({ width: 1280, height: 500 });
  await page.waitForSelector("#work-decide details.pgrp");
  const group = page.locator("#work-decide details.pgrp", { has: page.locator(".rq-review") }).last();
  const groupPerson = await group.getAttribute("data-person");
  await group.locator(".pgrp-facts").click();
  for (const [name, back] of [["Zurück", () => page.click("#rq-back")], ["browser", () => page.goBack()]]) {
    await group.locator(".rq-review").first().scrollIntoViewIfNeeded();
    await page.evaluate(() => window.scrollBy(0, 40));
    await page.waitForTimeout(100);
    const place = await scrolled(page);
    await group.locator(".rq-review").first().evaluate((el) => el.click());
    await page.waitForSelector("#request-page");
    await back();
    await page.waitForSelector("#work-decide details.pgrp");
    await page.waitForTimeout(700);
    check(`back from a review (${name}): the group is still open`, (await page.locator(`#work-decide details.pgrp[data-person="${groupPerson}"]`).getAttribute("open")) !== null);
    check(`back from a review (${name}): at the same place`, place > 0 && Math.abs((await scrolled(page)) - place) <= 2, `${place} / ${await scrolled(page)}`);
  }
  await page.setViewportSize(size);
}

async function checkFormDraftsAndLayout(page) {
  const size = page.viewportSize();
  await go(page, "uebersicht");
  await page.waitForSelector(".pt-act button");
  await page.setViewportSize({ width: 1024, height: 768 });
  await page.evaluate(() => document.fonts.ready);
  check("1024 px: logout fully visible", await page.locator(".rg-logout").evaluate(
    el => el.getBoundingClientRect().right <= innerWidth && document.documentElement.scrollWidth <= innerWidth));
  check("1024 px: decisions without horizontal scrolling", await page.locator(".pt-act button").first().evaluate(
    el => { const box = el.closest(".pn-scroll"); return box.scrollWidth <= box.clientWidth; }));
  await go(page, "antraege");
  await page.waitForSelector(".req-warn span");
  for (const width of [1024, 1280, 1440]) {
    await page.setViewportSize({ width, height: 768 });
    check(width + " px: conflict notices fully readable", await page.locator(".req-warn span").evaluateAll(
      items => items.length > 0 && items.every(el => el.scrollHeight <= el.clientHeight && el.scrollWidth <= el.clientWidth)));
  }
  await page.setViewportSize(size);

  await go(page, "verwaltung-einstellungen");
  const host = page.locator("#set-mail-host");
  const original = await host.inputValue();
  const overview = page.locator(".rg-nav-item").first();
  await host.fill("entwurf.example.com");
  await overview.click();
  await page.click("#confirm-cancel");
  check("mail server: cancel keeps the input", await host.inputValue() === "entwurf.example.com");
  await host.fill(original);
  await overview.click();
  await page.waitForSelector(".db");
  check("mail server: initial value without confirmation", !(await page.locator("#confirm").count()));

  await go(page, "konto?teil=benachrichtigungen");
  const email = page.locator("#me-email");
  const previous = await email.inputValue();
  await email.fill("entwurf@example.com");
  await page.click("#konto-darstellung");
  await page.click("#confirm-cancel");
  check("notifications: cancel keeps the email", await email.inputValue() === "entwurf@example.com");
  await page.click("#konto-darstellung");
  await page.click("#confirm-ok");
  await page.click("#konto-benachrichtigungen");
  check("notifications: discard restores the email", await email.inputValue() === previous);
  await page.click("#me-notify");
  await overview.click();
  await page.click("#confirm-ok");
  await page.waitForSelector(".db");
  check("notifications: confirmation also when a tick was changed", !(await page.locator("#me-notify").count()));
}

console.log("Manager Vertrieb");
const k = await session("t.kraemer");

await go(k, "rollen");
await k.waitForSelector(".role-box");
check("roles page shows the five visible roles", (await k.locator(".role-box").count()) === 5, String(await k.locator(".role-box").count()));
await k.locator(".role-box", { hasText: "Rolle Vertrieb" }).getByText("Inhalt und Mitglieder").click();
check("role expandable with rights and members", await k.locator(".role-detail").isVisible());
await k.screenshot({ path: "/out/rollen.png", fullPage: true });

await go(k, "personen");
await k.click("text=Person anlegen");
check("required fields marked with an asterisk",
  (await k.locator("#p-name").evaluate((el) => getComputedStyle(el.previousElementSibling, "::after").content)) === '" *"'
  && (await k.locator("#p-dept").evaluate((el) => getComputedStyle(el.previousElementSibling, "::after").content)) === "none");
await k.click("form >> text=Anlegen");
check("empty required field stops the submit", (await k.locator(".pp-name h1").count()) === 0
  && (await k.locator("#p-name").evaluate((el) => el.matches(":invalid"))));
await k.fill("#p-name", "Uwe Klicktest");
await k.fill("#p-email", "u.klicktest@example.com");
await k.fill("#p-dept", "Vertrieb");
await k.fill("#p-function", "Innendienst");
await k.fill("#p-manager", "Thomas Krämer");
// Entry relative to today: checklist items (due before the entry) must not become overdue,
// otherwise 'My tasks' deliberately shows them to administrators too.
const entryDate = new Date(Date.now() + 21 * 86400000).toISOString().slice(0, 10);
await k.fill("#p-entry", entryDate);
await k.selectOption("#p-area", { label: "Vertrieb · Bereich" });
await k.click("form >> text=Anlegen");
await k.waitForSelector(".pp-name h1", { timeout: 8000 });
check("person created and opened", (await k.locator(".pp-name h1").innerText()) === "Uwe Klicktest");
check("rights from rules there immediately", (await k.locator(".gr-row").count()) >= 6, String(await k.locator(".gr-row").count()));

const personBase = k.url().split("?")[0];
check("four tabs", (await k.locator(".pp-tab").count()) === 4);
check("rights tab shows the roles below (base role and Innendienst)", (await k.locator(".pp-roles .list-row", { hasText: "Basisrolle" }).count()) === 1 && (await k.locator(".pp-roles .list-row", { hasText: "Innendienst" }).count()) === 1);
// Whoever has scrolled down to the roles must see the form without scrolling themselves.
await k.evaluate(() => window.scrollTo(0, document.documentElement.scrollHeight));
const scrolledTo = await k.evaluate(() => window.scrollY);
await k.click(".pp-roles >> text=Rolle zuordnen");
await k.waitForSelector(".panel-form");
await k.waitForTimeout(300);
const rolePanel = await k.locator(".panel-form").evaluate((el) => { const r = el.getBoundingClientRect(); return { top: Math.round(r.top), bottom: Math.round(r.bottom), h: window.innerHeight }; });
check("role form opens in the visible area", rolePanel.top >= 0 && rolePanel.top < rolePanel.h - 100, `${JSON.stringify(rolePanel)} scrollY before ${scrolledTo}`);
console.log(`       (role form: ${JSON.stringify(rolePanel)}, scrollY before the click ${scrolledTo}, after ${await k.evaluate(() => window.scrollY)})`);
await k.screenshot({ path: "/out/person-rolle.png" });
await pick(k, "#action-role", /^Messeteam/);
await k.fill("#action-reason", "Messe 2027");
await k.click(".panel-form >> text=Sofort zuordnen");
check("role assigned directly", ...(await expectToast(k, "Gespeichert und protokolliert")));

await k.click("text=Recht hinzufügen");
await pick(k, "#action-catalog", /CRM, Benutzer/);
await k.fill("#action-until", isoIn(40));
await k.fill("#action-reason", "Kundenpflege");
await k.click(".panel-form >> text=Sofort erteilen");
check("right granted with expiry", ...(await expectToast(k, "Gespeichert und protokolliert")));
check("expiry visible", (await k.locator(".gr-src", { hasText: `bis ${shownIn(40)}` }).count()) === 1);

await k.click("text=Recht hinzufügen");
await pick(k, "#action-catalog", /Ordner Finanzen/);
check("high risk becomes a request", (await k.locator(".panel-form button[type=submit]").innerText()).includes("zwei Freigaben"));
await k.click(".panel-form >> text=Abbrechen");

await k.click(".pp-tab >> text=Stammdaten");
check("tab is in the address", k.url().includes("reiter=stammdaten"), k.url());
await k.reload();
await k.waitForSelector("#p-function");
check("tab stays after reloading", (await k.locator(".pp-tab.on").innerText()) === "Stammdaten" && (await k.locator(".pp-tab.on").getAttribute("aria-selected")) === "true");
await k.focus("#reiter-stammdaten");
await k.keyboard.press("ArrowRight");
check("switch tabs with arrow key", (await k.locator(".pp-tab.on").getAttribute("id")) !== "reiter-stammdaten"
  && await k.evaluate(() => document.activeElement?.classList.contains("on")));
await k.keyboard.press("ArrowLeft");
await k.waitForSelector("#p-function");
check("arrow key back", (await k.locator(".pp-tab.on").innerText()) === "Stammdaten");
await k.fill("#p-function", "Außendienst");
await k.click("form >> text=Speichern");
check("function change reassigns roles", ...(await expectToast(k, "entfernt")));
await k.fill("#exit-date", isoIn(90));
await k.fill("#exit-reason", "befristeter Vertrag");
await k.click("text=Austritt planen");
check("exit planned", ...(await expectToast(k, "Austritt geplant")));
check("notice in the header", (await k.locator(".pp-name .tag.warn").innerText()).includes(shownIn(90)));
await k.fill("#suspend-from", new Date().toISOString().slice(0, 10));
await k.fill("#suspend-reason", "Elternzeit");
await k.click("#suspend");
check("put rights on hold", ...(await expectToast(k, "ruhen")));
check("status 'dormant'", (await k.locator(".pp-name .tag", { hasText: "ruht" }).count()) === 1);
await k.click("#resume");
check("dormancy ended", ...(await expectToast(k, "gelten wieder")));
await k.screenshot({ path: "/out/person.png", fullPage: true });
await k.fill("#p-function", "Ungespeichert");
await k.click(".pp-tab >> text=Rechte");
check("unsaved master data: confirmation when switching tabs", (await k.locator("#confirm", { hasText: "Änderungen verwerfen" }).count()) === 1);
for (let i = 0; i < 4; i++) await k.keyboard.press("Tab");
check("focus stays in the dialog (Tab)", await k.evaluate(() => !!document.activeElement?.closest("#confirm")));
await k.keyboard.press("Shift+Tab");
await k.keyboard.press("Shift+Tab");
await k.keyboard.press("Shift+Tab");
check("focus stays in the dialog (Shift+Tab)", await k.evaluate(() => !!document.activeElement?.closest("#confirm")));
await k.click("#confirm-cancel");
check("cancel stays at the master data", (await k.locator(".pp-tab.on").innerText()) === "Stammdaten" && (await k.inputValue("#p-function")) === "Ungespeichert");
await k.click(".pp-tab >> text=Rechte");
await k.click("#confirm-ok");

await k.click("#compare-open");
await pick(k, "#compare-with", /^Anna Becker/);
await k.waitForSelector(".list.compare .list-row:not(.head)");
check("comparison shows differences", (await k.locator(".list.compare .warn-row").count()) >= 1);
await k.locator(".list.compare .warn-row", { hasText: "Postfach" }).locator("input[type=checkbox]").check();
await k.fill(".add-row .note-input", "wie im Team üblich");
await k.click("#compare-request");
check("missing items requested in one go", ...(await expectToast(k, "Anträge gestellt")));

// Search (Ctrl+K): request number and role
await go(k, "uebersicht");
await k.keyboard.press("Control+k");
await k.locator(".pal input").fill("#1");
check("search offers the request number", (await k.locator(".pal-item", { hasText: "Antrag #1" }).count()) === 1);
await k.keyboard.press("Enter");
await k.locator("#req-number").waitFor({ timeout: 8000 });
check("request number opens exactly this request", k.url().includes("nr=1") && (await k.locator(".req-row").count()) <= 1, k.url());
await k.click("#req-number button");
await k.waitForSelector(".req-row");
check("'Show all requests' lifts the selection", (await k.locator("#req-number").count()) === 0 && !k.url().includes("nr=1"));
await k.keyboard.press("Control+k");
await k.locator(".pal input").fill("Rolle Vertrieb");
await k.locator(".pal-item", { hasText: "Rolle:" }).first().waitFor({ timeout: 8000 });
await k.locator(".pal-item", { hasText: "Rolle:" }).first().click();
await k.waitForSelector("#role-search");
// The roles come from the server after the search field.
await k.locator(".role-box").first().waitFor({ timeout: 8000 }).catch(() => {});
check("search jumps to the role", (await k.inputValue("#role-search")) === "Rolle Vertrieb" && (await k.locator(".role-box").count()) >= 1, await k.inputValue("#role-search"));
await k.keyboard.press("Control+k");
await k.locator(".pal input").fill("Katalog");
await k.locator(".pal-item", { hasText: "Gehe zu Neuer Antrag" }).first().click({ timeout: 5000 });
await k.waitForTimeout(300);
check("search finds former page names (catalogue → request)", k.url().includes("#katalog"), k.url());

await go(k, "antraege");
await k.waitForSelector(".req-row");
check("requests with approval buttons", (await k.locator(".req-row button", { hasText: "Genehmigen" }).count()) >= 1);
const criticalRows = k.locator(".req-row").filter({ hasText: /Risiko hoch|Funktionstrennung/ });
check("requests list: no status by colour alone", (await colourOnly(k)).length === 0, JSON.stringify(await colourOnly(k)));
check("requests list: no quick approval for critical requests", (await criticalRows.locator("button", { hasText: /^Genehmigen$|^Als Ausnahme/ }).count()) === 0);
check("approval chain visible", (await k.locator(".req-row .kette .st").count()) >= 3 && (await k.locator(".req-row .kette .st.fertig").count()) >= 1);
await k.locator(".req-row", { hasText: "CRM, Benutzer" }).getByText("Ablehnen").first().click();
await k.waitForSelector(".dialog");
await k.fill("#reject-reason", "Elif bekommt CRM über die neue Rolle Außendienst");
await k.click(".dialog button[type=submit]");
check("reject with reason in the dialog", ...(await expectToast(k, "Abgelehnt")));
await k.locator(".req-row .linkbtn.small").first().click();
await k.fill(".comments .note-input", "Bitte noch die Kostenstelle nennen.");
await k.click(".comments >> text=Senden");
await k.waitForSelector(".comment");
check("query on the request", (await k.locator(".comment", { hasText: "Kostenstelle" }).count()) === 1);

// Approving waits a few seconds and can be withdrawn.
const approveButtons = () => k.locator(".req-row button", { hasText: /^Genehmigen$/ });
const approvable = await approveButtons().count();
await approveButtons().first().click();
await k.waitForSelector("#toast-undo", { timeout: 5000 });
check("approving offers undo", (await k.locator(".req-row .tag", { hasText: "wird genehmigt" }).count()) === 1);
await k.click("#toast-undo");
check("undo withdraws the approval", ...(await expectToast(k, "Genehmigung zurückgenommen")));
check("message has a close button", (await k.locator(".toast .toast-x").count()) === 1);
await k.click(".toast .toast-x");
check("message can be closed", (await k.locator(".toast").count()) === 0);
await k.waitForTimeout(6500);
check("withdrawn approval is not sent", (await approveButtons().count()) === approvable, `${await approveButtons().count()} statt ${approvable}`);

// Filters are in the address, the back key leads to the previous page.
await openFilters(k);
await k.selectOption("#req-risk", "high");
await k.waitForTimeout(300);
check("filter is in the address", k.url().includes("risiko=high"), k.url());
await k.reload();
await k.waitForSelector("#req-risk", { state: "attached" });
check("filter stays after reloading", (await k.locator("#req-risk").inputValue()) === "high");
check("set filter visible as chip", (await k.locator(".fbar-chip", { hasText: "hoch" }).count()) === 1 && (await k.locator(".fbar-n").innerText()) === "1");
await k.locator(".fbar-chip", { hasText: "hoch" }).locator(".chip-x").click();
check("chip removes the filter", (await k.locator("#req-risk").inputValue()) === "" && (await k.locator(".fbar-chip").count()) === 0);
await k.locator(".req-person").first().click();
await k.waitForSelector(".pp-name h1");
await k.goBack();
await k.waitForSelector(".req-row");
check("back key leads to the requests", new URL(k.url()).hash.startsWith("#antraege"), k.url());
await k.goForward();
await k.waitForSelector(".pp-name h1");
check("forward key leads to the person again", new URL(k.url()).hash.startsWith("#person"), k.url());
await go(k, "antraege");
await k.waitForSelector(".req-row");
await k.click(".seg-btn >> text=Alle");
await k.screenshot({ path: "/out/antraege.png", fullPage: true });

await go(k, "abgleich");
await k.waitForSelector(".sys-card");
check("reconciliation with four target systems and deviations", (await k.locator(".sys-card").count()) === 4 && (await k.locator(".list-row").count()) >= 3,
  `${await k.locator(".sys-card").count()} / ${await k.locator(".list-row").count()}`);
check("status of the snapshot per system", (await k.locator(".sys-card .tag.ok", { hasText: "Stand" }).count()) === 4);
check("reconciliation explains itself in plain words", (await k.locator(".pg-sub").innerText()).startsWith("Hier prüfst du, ob die Systeme zu Pakt passen"));
await k.locator(".list-row", { hasText: "Ben Seidel" }).locator(".amenu-btn").click();
check("action menu shows the steps", (await k.locator(".amenu-item").count()) === 3);
await k.click(".amenu-item >> text=Ausnahme");
check("keep deviation as an exception", ...(await expectToast(k, "Ausnahme")));
await k.click(".pp-tab >> text=Konten");
await k.waitForSelector("h3", { hasText: "Personen ohne Konto" });
check("accounts tab: active accounts after exit and people without account", (await k.locator("h3", { hasText: "Noch aktiv nach Austritt" }).count()) === 1);
await k.click(".pp-tab >> text=Ungenutzte Rechte");
await k.waitForSelector("h3", { hasText: "ungenutzt" });
check("unused rights tab", (await k.locator("h3", { hasText: "ungenutzt" }).count()) === 1);
await k.locator(".pp-tab", { hasText: "Ordner" }).click();
await k.waitForSelector(".banner");
check("folder rights only for the top-level company", (await k.locator(".banner", { hasText: "oberste Firma" }).count()) === 1);
await k.screenshot({ path: "/out/abgleich.png", fullPage: true });
await k.goto(personBase + "?reiter=ausstattung");
await k.waitForSelector(".pp-tab.on");
check("old address equipment leads to accounts and devices", (await k.locator(".pp-tab.on").innerText()) === "Konten und Geräte");
await k.goto(personBase + "?reiter=vergleich");
await k.waitForSelector(".pp-tab.on");
check("old address comparison leads to rights", (await k.locator(".pp-tab.on").innerText()) === "Rechte");

await go(k, "umsetzung");
await k.waitForSelector(".list.tasks .list-row", { state: "attached" });
check("IT tasks grouped per person", (await k.locator("details.pgrp", { hasText: "Jonas Weber" }).count()) === 1);
check("IT tasks for the new colleague visible", (await k.locator("details.pgrp", { hasText: "Jonas Weber" }).locator(".list-row").count()) >= 3);
check("manager does not fulfil themselves", (await k.locator(".list-row button", { hasText: "Umgesetzt" }).count()) === 0);
const jonasId = await k.evaluate(async () => (await (await fetch("/api/persons")).json()).find((p) => p.name === "Jonas Weber").id);
await go(k, `person${jonasId}`);
await k.waitForSelector(".pp-name h1");
const grHeads = (await k.locator(".gr-group h3").allInnerTexts()).map((h) => h.trim());
check("person page: rights grouped by type", grHeads.length > 0 && grHeads.every((h) => KINDS.includes(h)), grHeads.join(", "));
check("person page: IT task open", (await k.locator(".tag.info", { hasText: "IT-Aufgabe offen" }).count()) >= 3);
check("person page: open IT tasks", (await k.locator(".pending", { hasText: "Offene IT-Aufgaben" }).count()) === 1);
await k.click(".pp-tab >> text=Konten und Geräte");
check("person page: account in the AD", (await k.locator(".list-row", { hasText: "jweber" }).count()) === 1);
await k.waitForSelector(".card-box h3 >> text=Schlüssel, Karten, Geräte");
check("accounts and devices: one heading per section", (await k.locator(".pp h2").count()) === 0
  && (await k.locator(".pp h3", { hasText: "Konten in den Zielsystemen" }).count()) === 1
  && (await k.locator(".pp h3", { hasText: "Schlüssel, Karten, Geräte" }).count()) === 1);
await k.screenshot({ path: "/out/person-konten.png", fullPage: true });
check("access request as download", (await k.locator("a[href$='/disclosure']").count()) === 1);

await go(k, "berichte");
await k.waitForSelector(".kpi");
check("reports with key figures", (await k.locator(".kpi").count()) === 6);
check("CSV link present", (await k.locator("a[href='/api/reports/grants.csv']").count()) === 1);
check("audit report as PDF", (await k.locator("#report-pdf").count()) === 1);
check("reports: overview without log and costs", (await k.locator(".pp-tab.on", { hasText: "Überblick" }).count()) === 1 && (await k.locator(".cost-total").count()) === 0);
await k.click("#report-tab-rezertifizierung");
await k.waitForTimeout(300);
check("tab is in the address", k.url().includes("teil=rezertifizierung"), k.url());
check("schedule for the recertification", (await k.locator(".list-row", { hasText: "Halbjährliche Rezertifizierung" }).count()) === 1);
await k.screenshot({ path: "/out/berichte.png", fullPage: true });
await k.getByText("Öffnen").first().click();
await k.waitForSelector(".pp-back");
await k.waitForTimeout(800);
const before = await k.locator(".list-row").count();
await k.locator(".list-row").first().getByRole("button", { name: "Behalten" }).click();
await expectToast(k, "Behalten");
check("recertification: entry decided", (await k.locator(".list-row").count()) === before - 1, `${before} → ${await k.locator(".list-row").count()}`);
await k.screenshot({ path: "/out/rezertifizierung-offen.png", fullPage: true });

await go(k, "uebersicht");
check("no switch for drafts any more", (await k.locator(".dsw").count()) === 0);
await k.waitForSelector(".db .pn.stat");
const managerStats = await k.locator(".pn.stat").count();
check("dashboard: key figures for managers", managerStats >= 3, String(managerStats));
check("dashboard: time series with two lines", (await k.locator(".ts-svg .ts-l").count()) === 2);
check("dashboard: table of open requests", (await k.locator(".pt tbody tr").count()) >= 1);
await k.screenshot({ path: "/out/uebersicht.png", fullPage: true });
const chart = await k.locator(".ts-svg").boundingBox();
await k.mouse.move(chart.x + chart.width * 0.6, chart.y + chart.height * 0.4);
check("dashboard: tooltip on hover", (await k.locator(".ts-tip").count()) === 1);
await k.mouse.move(5, 5);
// Fail one request without taking the entire test instance offline.
const failOnce = (page, path) => page.route(path, route => route.fulfill({
  status: 409, json: { code: "test_error", message: "Testfehler" },
}), { times: 1 });
await failOnce(k, "**/api/dashboard?*");
await k.click("#db-refresh");
await k.waitForSelector("#db-retry");
check("same filters retain visibly stale results", await k.locator(".pn.stat").count() === managerStats
  && (await k.locator(".db-fail").innerText()).includes("letzte erfolgreiche"));
await k.click("#db-filter");
await failOnce(k, "**/api/dashboard?*");
await k.selectOption("#var-risk", "high");
await k.waitForSelector("#db-retry");
check("failed filter change clears previous figures", await k.locator(".pn.stat, .db .loading").count() === 0);
await k.click("#db-retry");
await k.waitForSelector(".db .pn.stat");
check("variable is in the address", k.url().includes("risiko=high"), k.url());
check("variable filters the table", (await k.locator(".pt tbody .tag").allInnerTexts()).every((t) => t === "hoch"));
await k.reload();
await k.waitForSelector(".db .pn.stat");
check("set filter visible on the button", (await k.locator("#db-filter small").innerText()) === "1");
check("set filter open after reloading, button highlighted", (await k.locator("#var-risk").isVisible())
  && (await k.locator("#db-filter").getAttribute("class")).split(" ").includes("on"), await k.locator("#db-filter").getAttribute("class"));
check("variable stays after reloading", (await k.locator("#var-risk").inputValue()) === "high");
await k.selectOption("#var-risk", "");
await k.waitForTimeout(700);
check("without filter no counter", (await k.locator("#db-filter small").count()) === 0);
await k.click(".db-bar h1");
await k.keyboard.press("j");
await k.keyboard.press("Enter");
await k.waitForSelector(".db-insp", { timeout: 5000 });
check("inspector with the keyboard (j, Enter)", (await k.locator(".db-insp .insp-chain li").count()) >= 1);
check("address shows the large panel", k.url().includes("panel=antraege"), k.url());
await k.screenshot({ path: "/out/lagebild-inspektor.png", fullPage: true });
await k.keyboard.press("Escape");
await k.waitForTimeout(400);
check("Esc leads back to the dashboard", (await k.locator(".db-insp").count()) === 0 && (await k.locator(".pn.stat").count()) === managerStats);
await k.keyboard.press("d");
await k.keyboard.press("r");
check("d r refreshes", ...(await expectToast(k, "Übersicht aktualisiert")));
await k.click("#db-range");
await k.click(".db-pick >> text=Letzte 7 Tage");
await k.waitForTimeout(800);
check("period 7 days", k.url().includes("zeitraum=7") && (await k.locator(".ts-x").count()) >= 5, k.url());
check("period menu closes after the choice", (await k.locator(".db-pick").count()) === 0);
await k.click("#db-range");
check("later is disabled while the period ends today", await k.locator("#db-later").isDisabled());
await k.click(".db-bar h1");
check("period menu closes on a click outside", (await k.locator(".db-pick").count()) === 0);
await k.click("#db-range");
await k.keyboard.press("Escape");
check("period menu closes with Esc", (await k.locator(".db-pick").count()) === 0);
await k.click("#db-range");
await k.selectOption("#db-interval", "300");
check("period menu closes after choosing the refresh", (await k.locator(".db-pick").count()) === 0);
await k.reload();
await k.waitForSelector(".db .pn.stat");
await k.click("#db-range");
check("automatic refresh stays after reloading", (await k.locator("#db-interval").inputValue()) === "300"
  && (await k.evaluate(() => localStorage.getItem("pakt-refresh"))) === "300");
// Keep the simulated clock separate from all other sessions.
for (const seconds of [60, 300]) {
  const ctx = await browser.newContext({ storageState: await k.context().storageState() });
  const poll = await ctx.newPage();
  await poll.clock.install();
  await poll.addInitScript(s => localStorage.setItem("pakt-refresh", String(s)), seconds);
  await poll.goto(BASE + "/#uebersicht");
  await poll.waitForSelector(".db .pn.stat");
  await poll.waitForLoadState("networkidle");
  const calls = [];
  poll.on("request", r => { if (r.url().includes("/api/")) calls.push(r); });
  const update = poll.waitForResponse(r => r.url().includes("/api/dashboard?"));
  await poll.clock.fastForward(seconds * 1000);
  await update;
  check("automatic refresh stays in background at " + seconds + "s", calls.length > 0
    && calls.every(r => r.headers()["x-pakt-background"] === "1"));
  const manual = poll.waitForRequest(r => r.url().includes("/api/dashboard?"));
  await poll.click("#db-refresh");
  check("manual refresh counts as activity", !(await manual).headers()["x-pakt-background"]);
  await ctx.close();
}
await k.selectOption("#db-interval", "0");
await k.click(".db-bar h1");
await k.keyboard.press("t");
await k.keyboard.press("ArrowLeft");
await k.waitForTimeout(800);
check("t ← shifts the period back", k.url().includes("ende="), k.url());
await k.click("#db-range");
check("later is possible again", !(await k.locator("#db-later").isDisabled()));
const endBefore = (k.url().match(/ende=([\d-]+)/) || [])[1];
await k.click("#db-earlier");
await k.waitForTimeout(800);
const endAfter = (k.url().match(/ende=([\d-]+)/) || [])[1];
check("earlier shifts the period", !!endAfter && endAfter < endBefore, `${endBefore} -> ${endAfter}`);
check("zoom button is gone", (await k.locator("[aria-label='Zeitraum vergrößern']").count()) === 0);
await go(k, "uebersicht");
await k.waitForSelector(".db .pn.stat");
const statTiles = await k.locator(".pn.stat").count();
const figureSize = (tile) => k.locator(`.tile[data-tile=${tile}] .stat-v`).evaluate((el) => parseFloat(getComputedStyle(el).fontSize));
check("figures that need action are larger", (await figureSize("offen")) > (await figureSize("aufgaben")));
check("manager: dashboard without technical tiles", (await k.locator(".tile[data-tile=laeufe], .tile[data-tile=ereignisse], .tile[data-tile=umsetzung]").count()) === 0
  && (await k.locator(".tile[data-tile=aufgaben]").count()) === 1);
await k.locator(".tile[data-tile=verlauf] .pn-btn").click();
await k.waitForSelector(".pn-small");
check("large view has 'shrink' in the same place", (await k.locator(".pn-small").count()) === 1);
await k.click(".pn-small");
await k.waitForTimeout(300);
check("shrink leads back", (await k.locator(".pn.stat").count()) === statTiles && !k.url().includes("panel="));
await k.locator(".tile[data-tile=verlauf] .pn-btn").click();
await k.waitForSelector(".pn-small");
await k.goBack();
await k.waitForTimeout(500);
check("browser back only leaves the large view", k.url().includes("#uebersicht") && (await k.locator(".pn.stat").count()) === statTiles, k.url());
await k.click("#db-edit");
await k.waitForSelector(".db-tune");
check("customise: tiles show an edit bar", (await k.locator(".tile-edit").count()) === 8);
await k.locator(".tile[data-tile=ueberfaellig] .tile-x").click();
await k.locator(".db-add", { hasText: "Läufe der Anbindungen" }).click();
await k.locator(".tile[data-tile=verlauf] .tile-acts button[aria-label$=breiter]").click();
check("width changed", (await k.locator(".tile[data-tile=verlauf]").getAttribute("class")).includes("w9"));
await k.locator(".tile[data-tile=verlauf]").dragTo(k.locator(".tile[data-tile=antraege]"));
await k.waitForTimeout(300);
check("drag and drop moves the tile", (await k.locator(".db-grid .tile").first().getAttribute("data-tile")) === "verlauf");
await k.screenshot({ path: "/out/dashboard-anpassen.png", fullPage: true });
await k.click("#db-done");
await go(k, "uebersicht");
await k.waitForSelector(".db .tile");
check("arrangement stays after reloading", (await k.locator(".db-grid .tile").first().getAttribute("data-tile")) === "verlauf"
  && (await k.locator(".tile[data-tile=ueberfaellig]").count()) === 0 && (await k.locator(".tile[data-tile=laeufe]").count()) === 1);
await k.click("#db-edit");
await k.click("#db-reset-layout");
await k.click("#db-done");
check("default restored", (await k.locator(".pn.stat").count()) === statTiles && (await k.locator(".db-grid .tile").first().getAttribute("data-tile")) === "antraege");
await go(k, "uebersicht");
await k.click("#nav-toggle");
check("navigation can be collapsed", (await k.locator(".rg.nav-shut").count()) === 1);
await k.click("#nav-toggle");
check("and expanded again", (await k.locator(".rg.nav-shut").count()) === 0);
check("system dark: dark mode", !(await k.locator(".app").getAttribute("class")).includes("light"));
// Reloading right away would cancel the request that saves the choice in the account.
const themeSaved = k.waitForResponse((r) => r.url().endsWith("/api/me/theme"));
await k.click("#theme-toggle");
await themeSaved;
check("quick switch changes to light", (await k.locator(".app").getAttribute("class")).includes("light"));
await go(k, "uebersicht");
check("light mode stays after reloading", (await k.locator(".app").getAttribute("class")).includes("light"));
await k.screenshot({ path: "/out/uebersicht-hell.png", fullPage: true });
await go(k, "rollen");
await k.screenshot({ path: "/out/rollen-hell.png", fullPage: true });
await go(k, "konto");
await k.click("#konto-darstellung");
check("My account: appearance section via the navigation", k.url().includes("teil=darstellung"), k.url());
await k.click("#theme-wie-system");
check("'like system' follows the system again (dark)", !(await k.locator(".app").getAttribute("class")).includes("light"));

await go(k, "personen");
await k.click("text=Import");
const importEntry = entryDate.split("-").reverse().join(".");
await k.fill("#import-text", `Personalnummer;Name;E-Mail;Bereich;Abteilung;Funktion;Eintritt\nP-8001;Ute Import;u.import@example.com;Vertrieb;Vertrieb;Innendienst;${importEntry}`);
await k.click("#import-check");
await k.locator(".banner", { hasText: "Vorschau" }).waitFor({ timeout: 10000 });
check("import: preview with a new person", (await k.locator(".list-row", { hasText: "Ute Import" }).locator(".tag.ok").count()) === 1);
await k.click("#import-apply");
check("import adopted", ...(await expectToast(k, "Übernommen")));

await go(k, "rollen");
check("role suggestions for managers", (await k.locator(".suggest").count()) === 1);

const unreadBefore = await k.locator("#bell .rg-badge").count();
await k.click("#bell");
check("bell opens the notifications", await k.locator(".notes-panel").isVisible());
await k.waitForTimeout(600);
check("new items stay highlighted while the box is open", unreadBefore === 0 || (await k.locator(".notes-panel .note.unread").count()) > 0);
await k.mouse.click(700, 600);
check("a click outside closes the notifications", (await k.locator(".notes-panel").count()) === 0);
await k.waitForTimeout(800);
check("read after closing", (await k.locator("#bell .rg-badge").count()) === 0);

console.log("Fulfillers");
const f = await session("m.fuchs");
await go(f, "umsetzung");
await f.waitForSelector(".list.tasks .list-row", { state: "attached" });
const firstGroup = f.locator("details.pgrp").first();
if ((await firstGroup.getAttribute("open")) === null) await firstGroup.locator("summary").click();
check("header names the number of tasks", /\d+ Aufgabe/.test(await firstGroup.locator("summary").innerText()), await firstGroup.locator("summary").innerText());
check("fulfillers see their tasks", (await f.locator(".seg-btn.on", { hasText: "Für mich" }).count()) === 1 && (await f.locator(".list.tasks .list-row").count()) >= 3);
check("without insight into the area no links to the person", (await f.locator(".pgrp-person, .list.tasks .linkbtn").count()) === 0);
const openedPerson = await firstGroup.getAttribute("data-person");
await f.locator(".list.tasks .list-row").first().getByText("Umgesetzt").click();
check("fulfilment confirmed", ...(await expectToast(f, "umgesetzt")));
await f.waitForTimeout(800);
check("group stays open after 'Fulfilled'", (await f.locator(`details.pgrp[data-person="${openedPerson}"]`).getAttribute("open")) !== null);
await f.screenshot({ path: "/out/umsetzung.png", fullPage: true });

console.log("Administrator");
const a = await session("admin", false);
await checkFormDraftsAndLayout(a);
await checkSignInFocus();
for (const part of [checkNavigationAndSetup, checkMenuKeys, checkPersonChoice, checkDraft, checkRequestHead, checkTaskList, checkWayBack]) await part(a);
await go(a, "uebersicht");
await a.waitForSelector(".db .pn.stat");
check("admin dashboard: six key figures", (await a.locator(".pn.stat").count()) === 6, String(await a.locator(".pn.stat").count()));
check("admin dashboard: schedule tile without centre point", !(await a.locator(".tile[data-tile=zeitplan]").innerText()).includes("·"));
check("admin dashboard: timeline of the connections", (await a.locator(".lane-svg").count()) >= 4, String(await a.locator(".lane-svg").count()));
check("no keyboard shortcut bar", (await a.locator(".db-keys").count()) === 0);
check("admin dashboard: no status by colour alone", (await colourOnly(a)).length === 0, JSON.stringify(await colourOnly(a)));

// Critical requests (high risk or segregation of duties) are decided on their own page.
const openRequests = await a.evaluate(async () => (await (await fetch("/api/requests")).json()).filter((r) => r.status === "open"));
const sodRequest = openRequests.find((r) => r.conflict && r.can_decide);
check("an open conflict request the administrator may decide", !!sodRequest, JSON.stringify(openRequests.map((r) => r.what)));
const sodRow = a.locator(".pt tbody tr", { hasText: sodRequest.what });
check("dashboard: critical request only offers Prüfen", (await sodRow.locator(".rq-review").count()) === 1 && (await sodRow.locator(".rg-sq.yes").count()) === 0);
await sodRow.locator(".rq-review").click();
await a.waitForSelector("#request-page .rq-compare");
check("Prüfen opens the request page", a.url().includes(`#antrag${sodRequest.id}`), a.url());
check("request page compares today and after approval", (await a.locator(".rq-col").count()) === 2
  && (await a.locator(".rq-line.add").count()) >= 1 && (await a.locator(".rq-line .rq-flag").count()) >= 1);
const conflictText = await a.locator(".rq-conflict").innerText();
check("conflict names both sides and the rule", /hat bereits „.+“/.test(conflictText) && /Neu dazu käme „.+“/.test(conflictText) && conflictText.includes("Regel:"), conflictText);
const ownSteps = (sodRequest.steps || []).filter((s) => s.mine).length;
check("'your turn' at every step the own approval completes", ownSteps > 0 && (await a.locator(".rq-you").count()) === ownSteps, String(ownSteps));
const afterText = await a.locator(".rq-after").innerText({ timeout: 3000 }).catch(() => "");
check("who is missing after the own approval", afterText.includes(sodRequest.steps.some((s) => !s.done_by && !s.mine) ? "Danach fehlt noch:" : "Damit sind alle Freigaben erteilt."), afterText);
check("the decision has its own heading", (await a.locator(".rq-bar h3", { hasText: "Deine Entscheidung" }).count()) === 1);
check("exception only after confirming the review", await a.isDisabled("#rq-approve"));
await a.check("#rq-checked");
check("confirmation enables the exception", await a.isEnabled("#rq-approve"));
await a.screenshot({ path: "/out/antrag.png", fullPage: true });
await a.click("#rq-reject");
await a.waitForSelector(".dialog");
check("reject from the request page asks for a reason", (await a.locator("#reject-reason").count()) === 1);
await a.keyboard.press("Escape");
const decidedRequest = (await a.evaluate(async () => (await (await fetch("/api/requests")).json()))).find((r) => r.status !== "open");
if (decidedRequest) {
  await go(a, `antrag${decidedRequest.id}`);
  await a.waitForSelector("#request-page .rq-bar");
  check("decided request: status instead of buttons", (await a.locator("#rq-approve, #rq-reject").count()) === 0);
}
await go(a, "antrag999999");
await a.waitForSelector(".rq-missing");
check("unknown request: hint with a way back", (await a.locator(".rq-missing button", { hasText: "Zur Antragsliste" }).count()) === 1);

// The way back restores the view the request was opened from.
const normalSize = a.viewportSize();
await a.setViewportSize({ width: 1280, height: 420 });
const openFromList = async () => {
  await go(a, "antraege?risiko=high");
  await a.waitForSelector(".req-row .rq-review");
  return a.evaluate(() => {
    window.scrollTo(0, 150);
    const top = window.scrollY;
    document.querySelector(".req-row .rq-review").click();
    return top;
  });
};
const listTop = await openFromList();
await a.waitForSelector("#request-page .rq-compare");
check("request page: way back to the list", (await a.locator("#rq-back").innerText({ timeout: 3000 }).catch(() => "")).includes("Zurück zur Liste"));
await a.locator(".rq-crumbs button").first().click();
await a.waitForSelector("#req-risk", { state: "attached" });
await a.waitForTimeout(1500);
check("back to the list keeps the filter", (await a.locator("#req-risk").inputValue()) === "high" && a.url().includes("risiko=high"), a.url());
const backTop = await a.evaluate(() => window.scrollY);
check("back to the list keeps the position", listTop > 0 && Math.abs(backTop - listTop) <= 2, `${backTop} instead of ${listTop}`);
await openFromList();
await a.waitForSelector("#request-page .rq-compare");
await a.locator(".rg-nav-item", { has: a.locator(".rg-nav-l", { hasText: /^Anträge$/ }) }).click();
await a.waitForSelector("#req-risk", { state: "attached" });
check("the menu opens the list without filters", (await a.locator("#req-risk").inputValue()) === "");
await a.setViewportSize(normalSize);
await go(a, "uebersicht");
await a.locator(".pt-act .rq-review").first().click();
await a.waitForSelector("#request-page .rq-compare");
await a.locator("#rq-back", { hasText: "Zurück zur Übersicht" }).click({ timeout: 3000 }).catch(() => {});
check("opened from the overview: back to the overview", await a.waitForSelector(".db .pn.stat", { timeout: 5000 }).then(() => true, () => false), a.url());

// Requests list: heading, own column names, and readable in a narrow window.
await go(a, "antraege");
await a.waitForSelector(".req-row .rq-review");
check("requests: how many wait for a decision", (await a.locator(".pg-sub", { hasText: /\d+ Antr(ag|äge) wart(et|en) auf deine Entscheidung/ }).count()) === 1);
check("requests: button for a new request", (await a.locator("#request-new").count()) === 1);
check("requests: conflicts have their own button text", (await a.locator(".req-row", { has: a.locator(".req-warn") }).locator(".rq-review").allInnerTexts()).every((x) => x === "Konflikt prüfen"));
// 1024 px is the narrowest width Pakt is made for (min-width in app.css).
await a.setViewportSize({ width: 1024, height: 768 });
await a.waitForTimeout(300);
check("1024 px: requests without horizontal scrolling", await a.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
check("1024 px: the conflict takes the full width of the row", await a.locator(".req-row", { has: a.locator(".req-warn") }).first().evaluate((row) => {
  const [warn, what, side] = [".req-warn", ".req-what", ".req-side"].map((c) => row.querySelector(c).getBoundingClientRect());
  return Math.abs(warn.left - what.left) <= 1 && Math.abs(warn.right - side.right) <= 1;
}));
await a.screenshot({ path: "/out/antraege-1024.png", fullPage: true });
await go(a, `antrag${sodRequest.id}`);
await a.waitForSelector("#request-page .rq-compare");
check("1024 px: request page without horizontal scrolling", await a.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
await a.screenshot({ path: "/out/antrag-1024.png", fullPage: true });
await a.setViewportSize(normalSize);
await go(a, "uebersicht");
await a.waitForSelector(".db .pn.stat");
check("administrator lands on the overview without 2FA setup", (await a.locator(".rg").count()) === 1);
await go(a, "konto");
check("recommendation and button for 2FA under My account", (await a.locator(".banner.warn", { hasText: "Empfehlung" }).count()) === 1);
await a.click("text=Zwei-Faktor einrichten");
await a.locator("code.secret").waitFor({ timeout: 10000 });
await a.click("text=Später, zurück zum Konto");
check("voluntary setup can be cancelled", (await a.locator(".rg").count()) === 1);
await a.click("text=Zwei-Faktor einrichten");
const adminSecret = a.locator("code.secret");
await adminSecret.waitFor({ timeout: 10000 });
await a.fill("#setup-code", totp(await adminSecret.innerText()));
await a.click("button[type=submit]");
await a.click("text=Notiert, weiter");
await a.waitForSelector(".rg");
await go(a, "konto");
check("2FA set up voluntarily", (await a.locator(".kv", { hasText: "Authenticator-App" }).count()) === 1);
check("navigation shows the security status", (await a.locator("#konto-sicherheit").innerText()).includes("Zwei-Faktor aktiv"));
await a.click("#konto-sitzungen");
await a.locator(".list-row .tag.ok", { hasText: "diese Sitzung" }).waitFor({ timeout: 5000 }).catch(() => {});
check("active sessions visible", (await a.locator(".list-row .tag.ok", { hasText: "diese Sitzung" }).count()) === 1);

// Passkey with Chromium's virtual authenticator (like Windows Hello).
const cdp = await a.context().newCDPSession(a);
await cdp.send("WebAuthn.enable");
await cdp.send("WebAuthn.addVirtualAuthenticator", {
  options: { protocol: "ctap2", transport: "internal", hasResidentKey: true, hasUserVerification: true, isUserVerified: true, automaticPresenceSimulation: true },
});
await a.click("#konto-sicherheit");
await a.fill("#passkey-name", "Laptop Büro");
await a.click("#passkey-add");
check("passkey set up via the browser", ...(await expectToast(a, "Passkey eingerichtet")));
check("passkey in the list", (await a.locator(".list-row", { hasText: "Laptop Büro" }).count()) === 1);
await failOnce(a, "**/api/logout");
await a.click(".rg-logout");
await a.waitForSelector("#logout-retry");
check("failed logout locks the view without claiming success", await a.locator(".rg, #login-passkey").count() === 0
  && !(await a.locator("body").innerText()).includes("Abgemeldet."));
await a.click("#logout-retry");
await a.waitForSelector("#login-passkey");
await a.reload();
await a.waitForSelector("#login-passkey");
check("login page offers Microsoft and passkey", (await a.locator("#login-sso").count()) === 1);
await a.click("#login-passkey");
await a.waitForSelector(".rg", { timeout: 15000 });
check("login without password with passkey", (await a.locator(".rg").count()) === 1);
await go(a, "konto?teil=sitzungen");
check("session shows the passkey", (await a.locator(".list-row", { hasText: "Passkey" }).count()) >= 1);

await go(a, "verwaltung-anbindungen");
await a.waitForSelector("#agent-name");
check("connections: sample agent", (await a.locator(".list-row", { hasText: "srv-mgmt01" }).count()) === 1);
check("fulfilment per target system", (await a.locator("[id^=route-mode-]").count()) === 5);
await a.fill("#agent-name", "Agent Klicktest");
await a.click("#agent-create");
await a.waitForSelector("#agent-code");
check("one-time code for the agent shown", /[A-Z0-9]{4}(-[A-Z0-9]{4}){3}/.test(await a.locator("#agent-code").innerText()));
await a.fill("#agent-name", "Agent mit Schlüssel");
await a.uncheck("#agent-enroll");
await a.click("#agent-create");
await a.waitForSelector("#agent-token");
check("key for the agent shown once", (await a.locator("#agent-token").innerText()).startsWith("rga_"));
await a.screenshot({ path: "/out/anbindungen.png", fullPage: true });

await go(a, "berichte");
await a.click("#report-tab-protokoll");
await a.waitForSelector("#audit-q");
await a.fill("#audit-q", "Anna");
await a.waitForTimeout(1200);
check("search the log", (await a.locator(".hist.audit li").count()) >= 1);
check("log as CSV", (await a.locator("#audit-export").getAttribute("href")).startsWith("/api/audit.csv?q=Anna"));
await a.click("#go-privacy");
await a.waitForSelector("#disclosure-person");
await pick(a, "#disclosure-person", /^Anna Becker/);
check("access request for a person", (await a.locator("#disclosure-download").count()) === 1);
check("retention periods adjustable", (await a.locator("#ret-persons").isDisabled()) === false);
await a.screenshot({ path: "/out/datenschutz.png", fullPage: true });
await a.click("#report-tab-kosten");
await a.waitForSelector(".cost-total", { timeout: 8000 }).catch(() => {});
check("from privacy back to a reports tab", (await a.locator(".pp-tab.on", { hasText: "Kosten" }).count()) === 1 && a.url().includes("teil=kosten"), a.url());
await go(a, "verwaltung-katalog");
await a.waitForSelector(".right-row");
check("rights catalogue in administration", (await a.locator(".right-row").count()) > 15);
check("segregation of duties listed", (await a.locator(".chip.member", { hasText: "✕" }).count()) === 2);
check("privileged right marked", (await a.locator(".right-row .tag.warn", { hasText: "privilegiert" }).count()) === 1);
check("catalogue shows the type", (await a.locator(".right-row .tag", { hasText: "Ordnerberechtigungen" }).count()) >= 3);
await a.selectOption("#cat-system", "files");
check("new entry: type suggested from the target system", (await a.locator("#cat-kind").inputValue()) === "folder", await a.locator("#cat-kind").inputValue());
await a.selectOption("#cat-kind", "other");
await a.selectOption("#cat-system", "exchange");
check("type chosen by hand stays", (await a.locator("#cat-kind").inputValue()) === "other");
await go(a, "verwaltung-konten");
await a.locator(".adm-row", { hasText: "Administrator" }).first().locator(".amenu-btn").click();
check("account menu: own account cannot be locked", await a.locator(".amenu-item", { hasText: "Sperren" }).isDisabled());
await a.keyboard.press("Escape");
await a.locator(".adm-row", { hasText: "pruefer" }).locator(".amenu-btn").click();
check("account menu: foreign account can be locked", (await a.locator(".amenu-item", { hasText: "Sperren" }).isDisabled()) === false);
await a.click(".amenu-item >> text=Person und E-Mail");
await pick(a, "#profile-person", /^Lars Brandt/);
await a.click("form >> text=Speichern");
check("account linked to person", ...(await expectToast(a, "Gespeichert")));
check("link visible", (await a.locator(".adm-row", { hasText: "pruefer" }).innerText()).includes("Lars Brandt"));
await a.screenshot({ path: "/out/katalog.png", fullPage: true });

console.log("Round 4: tasks, equipment, lists, operations, language");
await go(a, "aufgaben");
await a.waitForSelector(".work-h", { timeout: 8000 }).catch(() => {});
check("My tasks: several sections", (await a.locator(".work-h").count()) >= 2);
check("approvals grouped per person and collapsed", (await a.locator("#work-decide details.pgrp").count()) >= 2 && (await a.locator("#work-decide details.pgrp[open]").count()) === 0,
  String(await a.locator("#work-decide details.pgrp").count()));
const decideGroup = a.locator("#work-decide details.pgrp").first();
check("header names requests and risk", /Antr(ag|äge)/.test(await decideGroup.locator("summary").innerText()) && /Risiko/.test(await decideGroup.locator("summary").innerText()), await decideGroup.locator("summary").innerText());
await decideGroup.locator("summary").click();
check("a click on the header opens the requests", await decideGroup.locator(".req-row").first().isVisible());
check("My tasks: admin only gets items without a responsible group", (await a.locator("#work-checklist .list-row", { hasText: "zuständig: IT-Betrieb" }).count()) === 0);
await go(f, "aufgaben");
await f.waitForSelector(".work-h", { timeout: 8000 }).catch(() => {});
check("My tasks: checklists of the own group (IT operations)", (await f.locator("#work-checklist .list-row").count()) >= 1);
const workGroup = f.locator("#work-tasks details.pgrp").first();
if ((await workGroup.getAttribute("open")) === null) await workGroup.locator("summary").click();
const workPerson = await workGroup.getAttribute("data-person");
await workGroup.locator(".list-row").first().getByText("Umgesetzt").click();
await expectToast(f, "umgesetzt");
await f.waitForTimeout(800);
const sameGroup = f.locator(`#work-tasks details.pgrp[data-person="${workPerson}"]`);
check("My tasks: group stays open after an action", (await sameGroup.count()) === 0 || (await sameGroup.getAttribute("open")) !== null);
check("My tasks: number in the navigation", /\d/.test(await a.locator(".rg-nav-item", { has: a.locator(".rg-nav-l", { hasText: /^Meine Aufgaben$/ }) }).innerText()));
await a.screenshot({ path: "/out/aufgaben.png", fullPage: true });

await go(a, "ausstattung");
await a.waitForSelector("#check-mine");
const openItems = await a.locator(".list-row button", { hasText: "Erledigt" }).count();
check("checklist: open items", openItems >= 3);
await a.locator(".list-row button", { hasText: "Erledigt" }).first().click();
check("checklist item ticked off", ...(await expectToast(a, "Erledigt")));
check("checklist: one item fewer", (await a.locator(".list-row button", { hasText: "Erledigt" }).count()) === openItems - 1);

await a.click("#eq-tab-1");
await a.click("#asset-new");
await a.selectOption("#asset-kind", "card");
await a.fill("#asset-label", "Karte Klicktest");
await pick(a, "#asset-area", /Vertrieb/);
await a.click("#asset-save");
check("equipment created", ...(await expectToast(a, "Gespeichert")));
const cardRow = a.locator(".list-row", { hasText: "Karte Klicktest" });
check("new card is available", (await cardRow.locator(".tag", { hasText: "verfügbar" }).count()) === 1);
await cardRow.locator(".amenu-btn").click();
await a.click(".amenu-item >> text=Ausgeben");
await pick(a, "#issue-person", /^Anna Becker/);
await a.click("#issue-submit");
check("card issued", ...(await expectToast(a, "Ausgegeben")));
check("card shows who has it", (await a.locator(".list-row", { hasText: "Karte Klicktest" }).innerText()).includes("Anna Becker"));
await a.locator(".list-row", { hasText: "Karte Klicktest" }).locator(".amenu-btn").click();
await a.click(".amenu-item >> text=Zurücknehmen");
check("card taken back", ...(await expectToast(a, "Zurückgenommen")));
await a.screenshot({ path: "/out/ausstattung.png", fullPage: true });

await go(a, "personen");
await a.waitForSelector(".fbar-toggle");
check("people: filter collapsed at first", !(await a.locator("#flt-status").isVisible()));
await openFilters(a);
const allRows = await a.locator(".pg-row:not(.pg-row-h)").count();
await a.selectOption("#flt-kind", "external");
await a.waitForTimeout(300);
check("filter person type narrows down", (await a.locator(".pg-row:not(.pg-row-h)").count()) < allRows);
await a.selectOption("#flt-kind", "");
await a.selectOption("#flt-sort", "exit");
await a.waitForTimeout(300);
check("sorting by exit: exiting people on top", (await a.locator(".pg-row:not(.pg-row-h)").first().innerText()).match(/Lea Hoffmann|Ben Seidel/) !== null);
await a.selectOption("#flt-sort", "name");
const boxes = a.locator(".pg-row:not(.pg-row-h) input[type=checkbox]:not([disabled])");
await boxes.nth(0).check();
await boxes.nth(1).check();
check("bulk selection counts along", (await a.locator(".bulk-bar").innerText()).includes("2"));
await a.click("#bulk-assign");
await pick(a, "#bulk-role", /Messeteam/);
await a.fill("#bulk-reason", "Messe 2027, Klicktest");
await a.click("#bulk-submit");
check("bulk action carried out", ...(await expectToast(a, "zugeordnet")));

await go(a, "antraege");
await a.waitForSelector("#req-risk", { state: "attached" });
const allRequests = await a.locator(".list-row").count();
await openFilters(a);
await a.selectOption("#req-risk", "high");
await a.waitForTimeout(300);
check("request filter risk narrows down", (await a.locator(".list-row").count()) <= allRequests);

await go(a, "verwaltung-katalog");
await a.waitForSelector(".right-row");
check("catalogue shows costs", (await a.locator(".right-row", { hasText: "€/Monat" }).count()) >= 3);
await go(a, "berichte?teil=kosten");
await a.waitForSelector(".cost-total", { timeout: 8000 }).catch(() => {});
check("report costs per month", (await a.locator(".cost-total").count()) === 1);

await go(a, "verwaltung-checklisten");
await a.waitForSelector("#tpl-new");
check("checklist templates listed", (await a.locator(".list-row", { hasText: "Laptop" }).count()) >= 2);

await go(a, "verwaltung-import");
await a.waitForSelector("#admin-import-text");
await a.click("#imp-areas");
await a.fill("#admin-import-text", "Name;Art;Gehört zu\nKundenservice Klicktest;Bereich;Beispiel Vertrieb GmbH");
await a.click("#admin-import-check");
await a.locator(".banner", { hasText: "Vorschau" }).waitFor({ timeout: 10000 });
check("import areas: preview", (await a.locator(".list-row", { hasText: "Kundenservice Klicktest" }).count()) === 1);
await a.click("#admin-import-apply");
check("import areas adopted", ...(await expectToast(a, "Übernommen")));

await go(a, "verwaltung-betrieb");
await a.waitForSelector("#health-refresh");
check("health check: database ok", (await a.locator(".list-row", { hasText: "Datenbank" }).locator(".tag.ok").count()) === 1);
await a.screenshot({ path: "/out/betrieb.png", fullPage: true });
check("no licence card any more", (await a.locator("#license-card").count()) === 0);
check("version at the bottom of the navigation", /^Pakt \d+\.\d+\.\d+/.test(await a.locator("#version-foot .rg-ver-t").innerText()), await a.locator("#version-foot").innerText());
await a.locator("#version-update").waitFor({ timeout: 10000 }).catch(() => {});
check("administrator sees the available update at the bottom left", (await a.locator("#version-update").count()) === 1, await a.locator("#version-foot").innerText());
check("manager sees the version but no update button",
  (await k.locator("#version-foot .rg-ver-t").count()) === 1 && (await k.locator("#version-update").count()) === 0);

await go(a, "verwaltung-anbindungen");
await a.waitForSelector("#token-account");
await pick(a, "#token-account", /pruefer/);
await a.fill("#token-name", "Klicktest");
await a.click("#token-create");
await a.waitForSelector("#api-token");
check("API key shown once", (await a.locator("#api-token").innerText()).startsWith("rgt_"));

await go(a, "konto?teil=darstellung");
await a.waitForSelector("#lang-en");
await Promise.all([a.waitForEvent("load"), a.click("#lang-en")]);
await a.waitForSelector(".rg");
await a.waitForTimeout(800);
check("English: navigation translated", (await a.locator(".rg-nav").innerText()).includes("People"));
check("English navigation", (await a.locator(".rg-nav-item", { hasText: "IT tasks" }).count()) === 1
  && (await a.locator(".rg-nav-item", { hasText: "New request" }).count()) === 1
  && (await a.locator(".rg-nav-item", { hasText: "Devices and checklists" }).count()) === 1);
await go(a, "personen");
check("English: page titles", (await a.locator("h1").first().innerText()) === "People");
await go(a, "verwaltung-betrieb");
await a.waitForSelector("#health-refresh");
check("English: texts from the service translated", (await a.locator(".list-row", { hasText: "Database" }).count()) === 1);
await a.screenshot({ path: "/out/englisch.png", fullPage: true });
await go(a, "konto?teil=darstellung");
await a.waitForSelector("#lang-de");
await Promise.all([a.waitForEvent("load"), a.click("#lang-de")]);
await a.waitForSelector(".rg");
check("back to German", (await a.locator(".rg-nav").innerText()).includes("Personen"));

console.log("Round 5: security");
await go(a, "verwaltung-gruppen");
await a.waitForSelector("#group-name");
await a.fill("#group-name", "Admins mit Passkey");
await a.check("#group-passkey");
await a.click("form >> text=Anlegen");
check("group with passkey requirement created", ...(await expectToast(a, "Kontogruppe angelegt")));
check("groups: no status by colour alone", (await colourOnly(a)).length === 0, JSON.stringify(await colourOnly(a)));
const passkeyCard = a.locator(".group-card", { hasText: "Admins mit Passkey" });
check("card shows 'Passkey only' and 2FA requirement", (await passkeyCard.innerText()).includes("Nur Passkey") && (await passkeyCard.innerText()).includes("2FA Pflicht"));

await go(a, "verwaltung-bestaetigungen");
await a.locator(".banner", { hasText: "zweiter Administrator" }).waitFor({ timeout: 10000 });
check("confirmations: notice about only one administrator", (await a.locator(".banner.warn", { hasText: "nur einen aktiven Administrator" }).count()) === 1);
check("confirmations: nothing open", (await a.locator("text=Nichts wartet auf Bestätigung.").count()) === 1);

await go(a, "verwaltung-betrieb");
await a.waitForSelector("#admin-networks");
check("operations: access to administration", (await a.locator("text=Deine Adresse:").count()) === 1);
await a.locator(".list-row", { hasText: "Verschlüsselung der Sicherung" }).waitFor({ timeout: 60000 }).catch(() => {});
check("operations: backup encrypted", (await a.locator(".list-row", { hasText: "Verschlüsselung der Sicherung" }).locator(".tag.ok").count()) === 1);
check("operations: SIEM targets", (await a.locator(".list-row", { hasText: "SIEM" }).count()) === 2);
await a.fill("#admin-networks", "10.99.0.0/16");
await a.click("#admin-networks-save");
check("self-lockout prevented", ...(await expectToast(a, "aussperren")));
await a.screenshot({ path: "/out/betrieb-sicherheit.png", fullPage: true });

await go(a, "verwaltung-anbindungen");
await a.waitForSelector("#token-networks");
await pick(a, "#token-account", /pruefer/);
await a.fill("#token-name", "Mit Netz");
await a.fill("#token-networks", "10.0.0.0/8");
await a.click("#token-create");
await a.waitForSelector("#api-token");
check("API key with network", (await a.locator(".list-row", { hasText: "Mit Netz" }).innerText()).includes("10.0.0.0/8"));

await go(a, "verwaltung-protokoll");
await a.waitForSelector(".anchor-check");
await a.click(".anchor-check summary");
await a.fill("#anchor-id", "1");
await a.fill("#anchor-hash", "0".repeat(64));
await a.click("#anchor-check");
await a.waitForSelector("#anchor-result");
check("anchor check reports a deviation", (await a.locator("#anchor-result.bad").count()) === 1);

console.log("Round 6: help, updates, accessibility");
const fresh = await session("pruefer", false);
await go(fresh, "antraege");
await fresh.waitForSelector("h1");
check("no introduction boxes", (await fresh.locator(".page-intro").count()) === 0);
await fresh.keyboard.press("?");
await fresh.waitForSelector("#glossary");
check("help explains the current page", (await fresh.locator("#help-page", { hasText: "Freigabekette" }).count()) === 1);
check("key ? opens the terms", (await fresh.locator("#glossary .terms dt").count()) === 20);
check("help names the shortcuts of the overview", (await fresh.locator("#glossary .keys", { hasText: "genehmigen" }).count()) === 1);
check("help without a button for introductions", (await fresh.locator("#glossary", { hasText: "Einführungen wieder zeigen" }).count()) === 0);
await fresh.keyboard.press("Escape");
check("Esc closes the terms", (await fresh.locator("#glossary").count()) === 0);
await go(fresh, "rollen");
await fresh.click("#help-toggle");
await fresh.waitForSelector("#glossary");
check("help also explains the next page", (await fresh.locator("#help-page", { hasText: "Regel" }).count()) === 1);
await fresh.keyboard.press("Escape");
const headings = await a.locator(".rg-nav-h").allInnerTexts();
check("navigation: headings for the three groups", headings.join("|") === "Arbeitsbereich|Personen und Ausstattung|IT und Berichte", headings.join("|"));
check("navigation with new names", (await a.locator(".rg-nav-item", { hasText: "IT-Aufgaben" }).count()) === 1
  && (await a.locator(".rg-nav-item", { hasText: "Neuer Antrag" }).count()) === 1
  && (await a.locator(".rg-nav-item", { hasText: "Geräte und Checklisten" }).count()) === 1
  && (await a.locator(".rg-nav-item", { hasText: "Abgleich" }).count()) === 1
  && (await a.locator(".rg-nav-item", { hasText: "Übersicht" }).count()) === 1);
await go(fresh, "rollen");
await fresh.keyboard.press("Tab");
check("first tab stop jumps to the content", (await fresh.evaluate(() => document.activeElement?.className)) === "skip-link");
await fresh.keyboard.press("Enter");
check("jump sets the focus into the content", (await fresh.evaluate(() => document.activeElement?.id)) === "inhalt");

await go(a, "verwaltung-betrieb");
await a.waitForSelector("#version-card");
check("version card with installed version", (await a.locator("#version-card").innerText()).includes(INSTALLED));
check("security update from the feed shown", (await a.locator("#version-card .tag.bad", { hasText: "Sicherheitsupdate" }).count()) === 1);
check("what is new in the new version", (await a.locator("#version-card", { hasText: "schließt eine Lücke" }).count()) === 1);
await go(a, "verwaltung-anbindungen");
await a.waitForSelector("#agent-name");
const agentVersion = /\$Version = '([0-9.]+)'/.exec(readFileSync("/t/agent/pakt-agent.ps1", "utf8"))[1];
check("agent package shown as signed", (await a.locator(`text=Aktuelle Version des Agenten: ${agentVersion}, signiert`).count()) === 1);

console.log("Loading errors");
for (const [page, path, ready] of [["verwaltung-einstellungen", "**/api/admin/settings", "#set-mail-host"], ["ausstattung", "**/api/{assets,checklists}", ".list-row"]]) {
  await go(a, "uebersicht");
  await a.waitForSelector(".db .pn.stat");
  await failOnce(a, path);
  // Without reloading, otherwise the page would already have loaded once.
  await a.evaluate((hash) => { location.hash = hash; }, page);
  await a.waitForSelector(".load-retry", { timeout: 5000 }).catch(() => {});
  check(`${page}: a loading error is shown on the page`, (await a.locator(".load-fail", { hasText: "Testfehler" }).count()) >= 1);
  await a.locator(".load-retry").first().click({ timeout: 5000 }).catch(() => {});
  await a.waitForSelector(ready, { timeout: 5000 }).catch(() => {});
  check(`${page}: trying again loads the page`, (await a.locator(".load-fail").count()) === 0 && (await a.locator(ready).count()) >= 1);
}

console.log("Round 7: catalogue, folders, views, recertification");
const elifId = await k.evaluate(async () => (await (await fetch("/api/persons")).json()).find((p) => p.name === "Elif Kaya").id);
await go(k, "katalog");
await k.waitForSelector("#shop-person");
check("catalogue asks first for whom", (await k.locator(".pg-empty", { hasText: "für wen du etwas beantragst" }).count()) === 1);
await choosePerson(k, elifId);
await k.waitForSelector(".cat-row");
// Categories are the start view.
const heads = () => k.locator(".cat-head").evaluateAll((list) => list.map((el) => `${el.closest(".cat-group").dataset.group}:${el.getAttribute("aria-expanded")}`));
const firstHeads = await heads();
check("categories: only the first one is open", firstHeads.length >= 4 && firstHeads[0].endsWith(":true") && firstHeads.slice(1).every((x) => x.endsWith(":false")), firstHeads.join(" "));
const groupSum = (await k.locator(".cat-head .cat-n").allInnerTexts()).reduce((sum, n) => sum + Number(n), 0);
check("categories: together they contain every hit", (await k.locator(".shop-count").innerText()) === `${groupSum} Treffer`, String(groupSum));
check("request button disabled while nothing is selected", await k.locator("#cart-open").isDisabled());
check("start value of the status is 'all'", (await k.inputValue("#shop-state")) === "");
const folderEntry = await entry(k, "folder", "Ordner Finanzen, ändern");
await folderEntry.locator(".cat-more").click();
const folderInfo = await folderEntry.locator(".cat-info").innerText();
check("details: system, limit, approval path", ["Dateiserver", "höchstens 365 Tage", "Freigabeweg"].every((x) => folderInfo.includes(x)), folderInfo);
check("details do not select anything", await k.locator("#cart-open").isDisabled() && (await folderEntry.locator(".cat-more").getAttribute("aria-expanded")) === "true");
await folderEntry.locator(".shop-pick").click();
check("selected: marked in words and for screen readers", (await folderEntry.locator(".shop-pick").innerText()).trim() === "Ausgewählt" && (await folderEntry.locator(".shop-pick").getAttribute("aria-pressed")) === "true");
await folderEntry.locator(".shop-pick").focus();
check("selected: explanation of what another click does", (await folderEntry.locator(".shop-pick").evaluate((el) => getComputedStyle(el, "::after").content)).includes("Aus der Auswahl entfernen"));
const crmEntry = await entry(k, "app", "CRM, Benutzer");
check("price right at the entry", (await crmEntry.locator(".shop-cost").innerText()).includes("25,00 € im Monat"));
await crmEntry.locator(".shop-pick").click();
await (await entry(k, "rollen", "Rolle Messeteam")).locator(".shop-pick").click();
check("selection across categories, all stay open", (await k.locator("#cart-open .shop-n").innerText()) === "3" && (await k.locator(".cat-head[aria-expanded=true]").count()) >= 3);
check("category says how much is selected", (await k.locator(".cat-group[data-group=app] .cat-chosen").innerText()) === "1 ausgewählt");
const beforeSearch = (await heads()).join(" ");
await k.fill("#shop-search", "Team");
await k.waitForTimeout(200);
check("search opens every category with hits", (await k.locator(".cat-head[aria-expanded=false]").count()) === 0 && (await k.locator(".cat-row").count()) >= 2);
check("the counter ignores the search", (await k.locator("#cart-open .shop-n").innerText()) === "3");
await k.fill("#shop-search", "");
await k.waitForTimeout(200);
check("after the search the earlier state is back", (await heads()).join(" ") === beforeSearch, (await heads()).join(" "));
await k.selectOption("#shop-state", "held");
check("already held: status instead of a button", (await k.locator(".shop-pick").count()) === 0 && (await k.locator(".cat-pick .tag", { hasText: "vorhanden" }).count()) >= 1);
await k.selectOption("#shop-state", "");
await crmEntry.locator(".shop-pick").click();
check("a second click removes the entry", (await k.locator("#cart-open .shop-n").innerText()) === "2");

// The side window keeps everything when it is closed.
let batches = 0;
k.on("request", (r) => { if (r.method() === "POST" && r.url().endsWith("/api/requests/batch")) batches++; });
await k.evaluate(() => window.scrollTo(0, 120));
const shopTop = await k.evaluate(() => window.scrollY);
await k.locator("#cart-open").evaluate((el) => el.click());
await k.waitForSelector("#cart");
await k.waitForTimeout(100);
check("request summary: focus in the named dialog", (await focused(k)) === "cart" && (await k.locator("#cart[role=dialog][aria-modal=true]").getAttribute("aria-labelledby")) === "cart-title");
check("request summary: person with area and company", /Elif Kaya\s+Vertrieb · Beispiel Vertrieb GmbH/.test(await k.locator(".cart-who > span:last-child").innerText()), await k.locator(".cart-who").innerText());
check("request summary: both entries with their system", (await k.locator(".cart-list li").count()) === 2 && (await k.locator(".cart-list li", { hasText: "Dateiserver · " }).count()) === 1);
check("end date is mandatory because of the limit", (await k.locator("#cart-until").getAttribute("required")) !== null && (await k.locator("#cart-until-hint").innerText()).includes("höchstens 365 Tage"));
let inside = true;
for (let i = 0; i < 14; i++) {
  await k.keyboard.press(i < 11 ? "Tab" : "Shift+Tab");
  inside = inside && await k.evaluate(() => !!document.activeElement.closest("#cart"));
}
check("Tab stays inside the dialog", inside);
await k.locator("#cart-close").focus();
await k.keyboard.press("3");
await k.keyboard.press("Control+k");
await k.waitForTimeout(200);
check("no shortcut reaches the page behind", k.url().includes("#katalog") && (await k.locator(".pal").count()) === 0 && (await k.locator("#cart").count()) === 1);
await k.waitForSelector("#cart-sum-conflicts .tag.ok");
await k.click("#cart-send");
check("faults appear at the fields", (await k.locator("#cart-reason-fault").innerText()).includes("Begründung") && (await k.locator("#cart-until-fault").innerText()).includes("Enddatum") && (await focused(k)) === "cart-reason");
await k.fill("#cart-reason", "Projekt Messe, Klicktest");
await k.fill("#cart-until", isoIn(400));
check("a date beyond the limit is named", (await k.locator("#cart-until-fault").innerText()).includes(shownIn(365)) && (await k.locator("#cart-reason-fault").count()) === 0, await k.locator("#cart-until-fault").innerText());
await k.keyboard.press("Escape");
await k.waitForTimeout(150);
check("Esc closes, focus back on the button", (await k.locator("#cart").count()) === 0 && (await focused(k)) === "cart-open");
check("closing keeps position and open categories", (await heads()).join(" ") === beforeSearch, (await heads()).join(" "));
for (const [name, close] of [["back button", () => k.click("#cart-back")], ["X", () => k.click("#cart-close")], ["background", () => k.mouse.click(300, 500)]]) {
  await openCart(k);
  check(`reopened (${name}): input still there`, (await k.inputValue("#cart-reason")) === "Projekt Messe, Klicktest" && (await k.inputValue("#cart-until")) === isoIn(400));
  await close();
  await k.waitForTimeout(150);
  check(`${name} closes the summary`, (await k.locator("#cart").count()) === 0);
}
check("nothing has been submitted so far", batches === 0, String(batches));

// Another person: nothing of the first one may remain.
const lenaId = await k.evaluate(async (elif) => (await (await fetch("/api/persons")).json()).find((p) => p.id !== elif && p.my_level !== "view" && p.status === "active").id, elifId);
await choosePerson(k, lenaId);
await k.waitForSelector(".cat-row");
check("another person starts without a selection", await k.locator("#cart-open").isDisabled());
await k.locator(".shop-pick").first().click();
await openCart(k);
check("another person: empty form", (await k.inputValue("#cart-reason")) === "" && (await k.locator(".field-fault").count()) === 0);
await k.locator(".cart-list .icon-btn").first().click();
check("last entry removed: explanation and way back", (await k.locator(".cart-none").count()) === 1 && await k.locator("#cart-send").isDisabled() && (await k.locator("#cart-reason").count()) === 0);
await k.keyboard.press("Escape");
await k.waitForTimeout(150);
check("without a selection the focus returns to the search", (await focused(k)) === "shop-search");

// Many entries and long names: header and buttons stay reachable.
const longTitle = "Gemeinsames Projektlaufwerk Außendienst Süddeutschland und Österreich, Donaudampfschifffahrtsgesellschaft, ändern";
await k.route(`**/api/shop/${elifId}`, async (route) => {
  const response = await route.fetch();
  const page = await response.json();
  page.items.find((i) => i.title === "Ordner Finanzen, ändern").title = longTitle;
  await route.fulfill({ response, json: page });
});
await choosePerson(k, elifId);
await k.waitForSelector(".cat-row");
await shopView(k, "tabelle");
const free = k.locator(".shop-pick[aria-pressed=false]");
const many = Math.min(await free.count(), 25);
while (await free.count() && Number(await k.locator("#cart-open .shop-n").innerText()) < 25) await free.first().click();
check("table: every free entry can be selected", many >= 15 && (await k.locator("#cart-open .shop-n").innerText()) === String(many), String(many));
const size1 = k.viewportSize();
await k.setViewportSize({ width: 1024, height: 700 });
await openCart(k);
const fits = await k.evaluate(() => {
  const box = (id) => document.getElementById(id).getBoundingClientRect();
  const body = document.querySelector(".cart-b");
  return { shown: box("cart-title").top >= 0 && box("cart-send").bottom <= innerHeight && box("cart-send").right <= innerWidth, scrolls: body.scrollHeight > body.clientHeight,
    wide: body.scrollWidth > body.clientWidth || document.documentElement.scrollWidth > innerWidth };
});
check("many entries: title and buttons stay, content scrolls, nothing sticks out", fits.shown && fits.scrolls && !fits.wide, JSON.stringify(fits));
await k.screenshot({ path: "/out/antragsuebersicht-viele.png" });
await k.click("#cart-close");
await shopView(k, "kategorien");
await entry(k, "folder", longTitle);
check("1024 px: categories without horizontal scrolling", await k.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
await k.screenshot({ path: "/out/kategorien-1024.png", fullPage: true });
await k.setViewportSize(size1);
await k.unroute(`**/api/shop/${elifId}`);
await choosePerson(k, lenaId);
await choosePerson(k, elifId);
await k.waitForSelector(".cat-row");

await shopView(k, "kacheln");
await k.waitForSelector(".shop-tile");
check("tiles with status and approval chain", (await k.locator(".shop-tile .tag", { hasText: "vorhanden" }).count()) >= 3 && (await k.locator(".shop-tile .kette.plan").count()) >= 5);
const crmTile = k.locator(".shop-tile", { hasText: "CRM, Benutzer" });
check("tile: price at first sight, approval chain folded away", (await crmTile.locator(".shop-cost").innerText()).includes("25,00 € im Monat")
  && !(await crmTile.locator(".kette.plan").isVisible()));
await crmTile.locator("summary").click();
check("tile: details show approval chain and owner", await crmTile.locator(".kette.plan").isVisible() && (await crmTile.locator("details").innerText()).includes("Thomas Krämer"));
await k.screenshot({ path: "/out/katalog-details.png" });
await openFilters(k);
await k.selectOption("#shop-kind", "folder");
const folderTiles = await k.locator(".shop-tile").allInnerTexts();
check("filter type shows only folder rights", folderTiles.length > 0 && folderTiles.every((x) => x.includes("Ordner")), String(folderTiles.length));
await k.selectOption("#shop-kind", "");
await k.selectOption("#shop-state", "free");
check("status 'not held yet' hides what the person has", (await k.locator(".shop-tile").count()) > 0 && (await k.locator(".shop-tile.off").count()) === 0);
await k.locator(".shop-tile", { hasText: "Ordner Finanzen, ändern" }).locator(".shop-pick").click();
await k.locator(".shop-tile", { hasText: "Rolle Messeteam" }).locator(".shop-pick").click();
check("the request counts along", (await k.locator("#cart-open .shop-n").innerText()) === "2");
check("selected tiles are marked", (await k.locator(".shop-tile.on").count()) === 2);
await k.screenshot({ path: "/out/katalog.png", fullPage: true });
await openCart(k);
await k.waitForSelector("#cart-sum-conflicts .tag.ok");
const sum = await k.locator("#cart-sum").innerText();
check("summary: scope, duration with its right, no conflicts", sum.includes("1 Recht, 1 Rolle") && sum.includes("höchstens 365 Tage")
  && sum.includes("Ordner Finanzen, ändern") && sum.includes("keine Konflikte"), sum);
check("summary: unknown prices are named", /ohne hinterlegten Preis|kein Preis hinterlegt/.test(sum), sum);
await k.click("#cart-back");
await shopView(k, "tabelle");
check("table shows what is selected", (await k.locator(".shop-table .shop-pick.on").count()) === 2);
await k.screenshot({ path: "/out/katalog-tabelle.png", fullPage: true });
await openCart(k);
await k.fill("#cart-reason", "Projekt Messe, Klicktest");
check("expiry date is mandatory because a right lasts 365 days at most", (await k.locator("#cart-until").getAttribute("required")) !== null);
await k.fill("#cart-until", new Date(Date.now() + 60 * 86400000).toISOString().slice(0, 10));
await k.waitForSelector("#cart-send:enabled");
await k.evaluate(() => { const form = document.getElementById("cart"); form.requestSubmit(); form.requestSubmit(); });
check("submitted as one request", ...(await expectToast(k, "Antrag gestellt: 2")));
check("submitted exactly once, even when triggered twice", batches === 1, String(batches));
check("afterwards on the requests page with an empty selection", k.url().includes("#antraege") && (await k.locator("#cart").count()) === 0);

// A loading error must not discard who and what was chosen.
await go(k, "katalog");
await k.waitForSelector(".cat-row");
await k.locator(".shop-pick").first().click();
await go(k, "antraege");
await failOnce(k, `**/api/shop/${elifId}`);
await k.evaluate(() => { location.hash = "katalog"; });
await k.waitForSelector(".load-retry", { timeout: 5000 }).catch(() => {});
check("loading error: the person stays chosen", (await chosenPerson(k)) === String(elifId));
await k.locator(".load-retry").click({ timeout: 5000 }).catch(() => {});
await k.waitForSelector(".cat-row", { timeout: 5000 }).catch(() => {});
check("loading error: the selection is still there after trying again", (await k.locator("#cart-open .shop-n").innerText({ timeout: 2000 }).catch(() => "")) === "1");
await k.locator(".shop-pick.on").first().click({ timeout: 2000 }).catch(() => {});

// Privileged rights: hours instead of a date.
await go(k, "katalog");
await k.waitForSelector(".cat-row");
await k.fill("#shop-search", "Webshop, Administrator");
await k.locator(".shop-pick").first().click();
await openCart(k);
await k.waitForSelector("#cart-send:enabled");
check("privileged right: hours, no end date", (await k.locator("#cart-hours").count()) === 1 && (await k.locator("#cart-until").count()) === 0);
const mostHours = Number(await k.locator("#cart-hours").getAttribute("max"));
await k.fill("#cart-reason", "Wartung, Klicktest");
await k.fill("#cart-hours", String(mostHours + 1));
await k.click("#cart-send");
check("privileged right: the real limit applies", (await k.locator("#cart-hours-fault").innerText()).includes(`1 bis ${mostHours}`) && batches === 1, String(mostHours));
await k.locator(".cart-list .icon-btn").first().click();
await k.click("#cart-back");

// "Like a colleague": everything missing at once.
await k.fill("#shop-search", "");
await openFilters(k);
const colleagueId = await k.locator("#shop-colleague option").nth(1).getAttribute("value");
await k.selectOption("#shop-colleague", colleagueId);
await k.waitForSelector("#shop-add-all");
const missingRights = await k.evaluate(async ([person, other]) => {
  const page = await (await fetch(`/api/shop/${person}`)).json();
  const keys = page.colleagues.find((c) => c.id === Number(other)).keys;
  return page.items.filter((i) => i.state === "free" && keys.includes(i.key)).length;
}, [elifId, colleagueId]);
await k.click("#shop-add-all");
await k.click("#shop-add-all").catch(() => {});
check("bulk selection adds everything missing, once", Number(await k.locator("#cart-open .shop-n").innerText()) === missingRights, String(missingRights));

await go(a, "verwaltung-katalog");
await a.evaluate(async () => {
  const catalog = await (await fetch("/api/catalog")).json();
  const csrf = (await (await fetch("/api/session")).json()).csrf;
  const id = (title) => catalog.find((c) => c.title === title).id;
  const post = (url, body) => fetch(url, { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify(body) });
  const people = await (await fetch("/api/persons")).json();
  await post("/api/admin/conflicts", { a_id: id("CRM, Benutzer"), b_id: id("Ordner Marketing, lesen"), reason: "Klicktest" });
  await post(`/api/persons/${people.find((p) => p.name === "Markus Schulz").id}/grants`, { catalog_id: id("CRM, Benutzer"), reason: "Klicktest" });
});
await go(a, "katalog");
await choosePerson(a, "Markus Schulz");
await a.waitForSelector(".cat-row");
await a.fill("#shop-search", "Ordner Marketing, lesen");
await a.locator(".shop-pick").first().click();
await openCart(a);
await a.waitForSelector(".conflict");
check("conflict before submitting, button disabled", await a.locator("#cart-send").isDisabled());
check("summary: conflict is open", (await a.locator("#cart-sum-conflicts .tag.bad").count()) === 1);
await a.screenshot({ path: "/out/konflikt.png", fullPage: true });
await a.check("#cart-accept");
check("summary: conflict as an exception", (await a.locator("#cart-sum-conflicts .tag.warn").innerText()).includes("Ausnahme"));
check("conflict accepted as an exception: can be submitted", await a.locator("#cart-send").isEnabled());
await a.click("#cart-back");
await a.locator(".shop-pick.on").first().click();
await failOnce(a, "**/api/shop/check");
await a.locator(".shop-pick").first().click();
await openCart(a);
await a.waitForSelector("#cart-retry");
check("failed validation blocks submission", await a.locator("#cart-send").isDisabled());
check("summary: nothing claimed without a check", (await a.locator("#cart-sum .tag.ok").count()) === 0 && !(await a.locator("#cart-sum").innerText()).includes("€"));
await a.click("#cart-retry");
await a.waitForSelector("#cart-accept");
check("new validation needs new consent", !await a.isChecked("#cart-accept") && await a.isDisabled("#cart-send"));
await a.locator(".conflict-side", { hasText: "Ordner Marketing, lesen" }).locator(".conflict-keep").click();
await a.waitForSelector(".give-up");
await a.waitForTimeout(800);
check("conflict resolved: the other right is given up", (await a.locator(".conflict").count()) === 0 && (await a.locator(".give-up", { hasText: "CRM, Benutzer" }).count()) === 1);
check("what is given up is counted separately", (await a.locator("#cart-open .shop-n").allInnerTexts()).join("|") === "1|1 Abgabe", (await a.locator("#cart-open .shop-n").allInnerTexts()).join("|"));
await a.locator(".give-up .icon-btn").click();
await a.waitForSelector(".conflict");
check("giving up can be undone", (await a.locator(".give-up").count()) === 0);
await a.locator(".conflict-side", { hasText: "Ordner Marketing, lesen" }).locator(".conflict-keep").click();
await a.waitForSelector(".give-up");
await a.waitForSelector("#cart-send:enabled");
check("summary: giving up saves money", (await a.locator("#cart-sum").innerText()).includes("−25,00 € im Monat"), await a.locator("#cart-sum").innerText());
await a.screenshot({ path: "/out/warenkorb-summe.png", fullPage: true });
check("then it can be submitted", await a.locator("#cart-send").isEnabled());
await a.click("#cart-back");

await go(a, "abgleich");
await a.locator(".pp-tab", { hasText: "Ordner" }).click();
await a.waitForSelector(".ft-row");
check("folder tree with subfolders", (await a.locator(".ft-row").count()) >= 10 && (await a.locator(".ft-row.ind-1").count()) >= 5);
await a.locator(".ft-name", { hasText: "Vertrieb" }).first().click();
await a.waitForSelector(".fpeople");
check("access path with groups", (await a.locator(".fpath", { hasText: "GG_Vertrieb" }).count()) >= 1);
await a.screenshot({ path: "/out/ordner.png", fullPage: true });
const allFolders = await a.locator(".ft-row").count();
await a.locator(".ft-open[aria-expanded]").first().click();
check("branch collapsed", (await a.locator(".ft-row").count()) < allFolders);
await a.locator(".ft-open[aria-expanded]").first().click();
await openFilters(a);
await pick(a, "#folder-person", "Elif Kaya");
await a.waitForTimeout(900);
check("only folders of one person", (await a.locator(".ft-row", { hasText: "Buchhaltung" }).count()) === 0 && (await a.locator(".ft-row", { hasText: "Vertrieb" }).count()) >= 1);
await a.click("#view-save-ordner");
await a.fill(".view-form .note-input", "Elifs Ordner");
await a.click(".view-form button[type=submit]");
check("view saved", ...(await expectToast(a, "Ansicht gespeichert")));
await go(a, "abgleich");
await a.locator(".pp-tab", { hasText: "Ordner" }).click();
await a.waitForSelector(".ft-row");
await pick(a, "#view-ordner", "Elifs Ordner");
await a.waitForTimeout(900);
check("view restores the filters", (await a.locator("#folder-person").inputValue()) === String(elifId));
await a.click("#view-delete-ordner");
await a.waitForSelector("#confirm");
check("deleting asks for confirmation", (await a.locator("#confirm-title").innerText()).includes("Elifs Ordner"), await a.locator("#confirm-title").innerText());
let cancelFocused = false;
for (let i = 0; i < 20 && !cancelFocused; i++) {
  cancelFocused = (await a.evaluate(() => document.activeElement?.id)) === "confirm-cancel";
  if (!cancelFocused) await a.waitForTimeout(100);
}
check("focus is on Cancel", cancelFocused, await a.evaluate(() => `${document.activeElement?.tagName}#${document.activeElement?.id}`));
await a.keyboard.press("Escape");
check("Esc cancels the deletion", (await a.locator("#confirm").count()) === 0 && (await a.locator("#view-delete-ordner").count()) === 1);
await a.click("#view-delete-ordner");
await a.click("#confirm-ok");
check("view deleted after confirmation", ...(await expectToast(a, "Ansicht gelöscht")));

await go(k, "personen");
await k.waitForSelector(".fbar");
const download = k.waitForEvent("download");
await k.locator("button", { hasText: "Export" }).first().click();
await k.locator(".amenu-item", { hasText: "Excel" }).click();
const file = await download;
check("list downloaded as Excel", /^personen-.*\.xlsx$/.test(file.suggestedFilename()), file.suggestedFilename());
check("export confirms the number of rows", ...(await expectToast(k, "exportiert")));
await k.screenshot({ path: "/out/personen-ansicht.png" });

const reviewId = await k.evaluate(async () => {
  const open = (await (await fetch("/api/reviews")).json()).find((r) => !r.closed);
  if (open) return open.id;
  const csrf = (await (await fetch("/api/session")).json()).csrf;
  const me = await (await fetch("/api/me")).json();
  const body = { area_id: me.areas.find((x) => x.name === "Beispiel Vertrieb GmbH").id, title: "Klicktest", due_date: new Date(Date.now() + 20 * 86400000).toISOString().slice(0, 10) };
  return (await (await fetch("/api/reviews", { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify(body) })).json()).id;
});
await go(k, `pruefung${reviewId}`);
await k.waitForSelector("#review-progress");
check("progress of the recertification", (await k.locator("#review-progress").innerText()).includes("offen"));
check("recommendations shown", (await k.locator(".tag", { hasText: "Empfehlung:" }).count()) >= 1);
await k.screenshot({ path: "/out/rezertifizierung.png", fullPage: true });
check("'don't know' is offered", (await k.locator(".review-unsure").count()) >= 1);
await k.locator(".review-unsure").last().click();
await k.waitForSelector(".forward-form, .forward");
await k.waitForTimeout(700);
await k.screenshot({ path: "/out/weitergeben.png", fullPage: true });
await k.locator(".forward-form button[type=submit], .forward button[type=submit]").first().click();
check("'don't know': passed on", ...(await expectToast(k, "eitergegeben")));
await k.check("#review-all");
await k.click("#review-advice");
check("recommendations adopted", ...(await expectToast(k, "Empfehlungen übernommen")));

console.log("Round 7: setup and settings");
await go(a, "uebersicht");
await a.waitForSelector("#setup-card");
check("dashboard shows the setup status", /Einrichtung zu \d+ %/.test(await a.locator("#setup-card").innerText()));
await a.screenshot({ path: "/out/dashboard.png", fullPage: true });
await go(a, "verwaltung-einstellungen");
await a.waitForSelector("#set-mail-host");
check("settings: five sections", (await a.locator(".settings .card-box").count()) === 5);
const mailForm = a.locator("section.card-box", { has: a.locator("#set-mail-host") });
await mailForm.locator(".set-test").click();
await mailForm.locator(".banner").waitFor({ timeout: 15000 });
check("mail server checked", (await mailForm.locator(".banner.ok").count()) === 1, await mailForm.locator(".banner").innerText());
await a.screenshot({ path: "/out/einstellungen.png", fullPage: true });
await go(a, "verwaltung-einrichtung");
await a.waitForSelector("#setup-steps");
await a.click("#selfcheck-run");
await a.waitForSelector("#selfcheck .health .list-row", { timeout: 30000 });
check("self-check with notices", (await a.locator("#selfcheck .list-row").count()) >= 20 && (await a.locator("#selfcheck .tag.bad").count()) >= 1);
check("remove sample data blocked without the sentence", await a.locator("#demo-remove").isDisabled());
await a.screenshot({ path: "/out/einrichtung.png", fullPage: true });
await go(a, "verwaltung-uebernahme");
await a.waitForSelector("#adopt-ous");
await a.locator("#adopt-ous .btn").first().click();
check("adoption shows OUs", (await a.locator("#adopt-ous label.check").count()) >= 3, String(await a.locator("#adopt-ous label.check").count()));
await a.locator("#adopt-groups .btn").first().click();
await a.click("#adopt-check");
await a.waitForSelector("#adopt-apply", { timeout: 15000 });
check("check shows the result before adopting", (await a.locator(".adopt-foot").innerText()).length > 20);
await a.screenshot({ path: "/out/uebernahme.png", fullPage: true });
// Switch tabs faster than the answers arrive: late answers must not touch disposed tabs
// any more (formerly a crash 'reactive value ... disposed' after accounts → adoption → continue).
const problemsBefore = problems.length;
const tabCount = await a.locator(".adm-nav .adm-nav-item").count();
for (let round = 0; round < 3; round++) {
  for (let i = 0; i < tabCount; i++) await a.locator(".adm-nav .adm-nav-item").nth(i).click({ noWaitAfter: true });
}
await a.waitForTimeout(1500);
check("quick tab switching without a crash", problems.length === problemsBefore, problems.slice(problemsBefore).join(" | "));
await go(a, "verwaltung-betrieb");
await a.waitForSelector("#update-channel");
check("support period", (await a.locator("#support-state").count()) === 1);
await a.selectOption("#update-channel", "preview");
check("channel switched", ...(await expectToast(a, "anal")));
check("preview version visible", (await a.locator("#version-card", { hasText: PREVIEW }).count()) === 1);
await a.screenshot({ path: "/out/betrieb.png", fullPage: true });
await a.selectOption("#update-channel", "stable");
await a.waitForTimeout(800);

const setTheme = (page, theme) => page.evaluate(async (value) => {
  const csrf = (await (await fetch("/api/session")).json()).csrf;
  await fetch("/api/me/theme", { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify({ theme: value }) });
}, theme);
await setTheme(a, "light");
for (const [hash, name] of [["katalog", "katalog"], ["verwaltung-einrichtung", "einrichtung"], ["uebersicht", "dashboard"], ["verwaltung-einstellungen", "einstellungen"], ["abgleich", "ordner"], [`pruefung${reviewId}`, "rezertifizierung"]]) {
  await go(a, hash);
  if (hash === "katalog") {
    await choosePerson(a, "Elif Kaya");
    await a.waitForSelector(".shop-pick");
    await a.locator(".shop-pick").first().click();
  }
  if (hash === "abgleich") {
    await a.locator(".pp-tab", { hasText: "Ordner" }).click();
    await a.waitForSelector(".ft-row");
    await a.locator(".ft-name", { hasText: "Vertrieb" }).first().click();
  }
  await a.waitForTimeout(900);
  await a.screenshot({ path: `/out/${name}-hell.png`, fullPage: true });
}
await setTheme(a, "system");

console.log("Round 6b: main companies, tiles, access windows");
await go(a, "verwaltung-bereiche");
await a.waitForSelector(".firm-hero");
check("areas: main company with key figures", (await a.locator(".firm-hero .fkpi").count()) === 4);
check("areas as tiles", (await a.locator(".u-tile:not(.add)").count()) >= 2, String(await a.locator(".u-tile:not(.add)").count()));
const logistics = a.locator(".acc-toggle", { hasText: "Beispiel Logistik GmbH" });
check("subsidiary expanded", (await logistics.getAttribute("aria-expanded")) === "true");
await logistics.click();
check("subsidiary collapsed", (await logistics.getAttribute("aria-expanded")) === "false" && (await a.locator(".u-tile", { hasText: "Einkauf" }).count()) === 0);
await a.screenshot({ path: "/out/bereiche-kacheln.png", fullPage: true });
await a.locator(".u-tile", { hasText: "Buchhaltung" }).click();
await a.waitForSelector(".drawer");
check("area window: own assignment", (await a.locator(".drawer .dr-row:not(.inh)", { hasText: "Claudia Graf" }).count()) === 1);
check("area window: inherited from above", (await a.locator(".drawer .dr-row.inh").count()) >= 1);
await a.waitForTimeout(400);
await a.screenshot({ path: "/out/bereich-fenster.png" });
await a.click(".drawer-x");
await a.click("#firm-switch");
check("company switch lists the main company", (await a.locator(".firm-item", { hasText: "Beispiel Holding" }).count()) === 1);
await a.screenshot({ path: "/out/firmenwechsel.png" });
await a.click("#firm-new");
await a.waitForSelector("#area-name");
await a.fill("#area-name", "Mustermann GmbH");
await a.click("form.create-form >> text=Anlegen");
check("main company created", ...(await expectToast(a, "Angelegt")));
await a.click("#firm-switch");
await a.locator(".firm-item", { hasText: "Mustermann GmbH" }).click();
await a.waitForSelector(".firm-hero");
check("switched: only the new company", (await a.locator(".firm-hero h3").innerText()) === "Mustermann GmbH" && (await a.locator(".u-tile", { hasText: "Buchhaltung" }).count()) === 0);
for (const unit of ["Vertrieb", "Produktion"]) {
  await a.click("#new-unit");
  await a.fill("#area-name", unit);
  await a.click("form.create-form >> text=Anlegen");
  await expectToast(a, "Angelegt");
}
check("areas of the new company as tiles", (await a.locator(".u-tile:not(.add)").count()) === 2);
await go(a, "verwaltung-konten");
await a.waitForSelector(".adm-filter");
check("accounts: in the new company only administrators", (await a.locator(".adm-row.acc-row:not(.adm-head)", { hasText: "e.kaya" }).count()) === 0);
await a.locator(".adm-filter .seg-btn", { hasText: "Alle Konten" }).click();
await a.locator(".adm-row", { hasText: "e.kaya" }).locator(".open-access").click();
await a.waitForSelector(".drawer .lv-table");
await a.locator(".lv-row", { hasText: "Vertrieb" }).locator(".seg-b", { hasText: "Verwalten" }).click();
check("access window: level set", ...(await expectToast(a, "Zugriff vergeben")));
check("access window stays open and shows the level", (await a.locator(".lv-row", { hasText: "Vertrieb" }).locator(".seg-b.on").innerText()) === "Verwalten");
await a.locator(".lv-row", { hasText: "Mustermann GmbH" }).locator(".seg-b", { hasText: "Sehen" }).click();
await expectToast(a, "Zugriff vergeben");
check("inherited level visible below", (await a.locator(".lv-row", { hasText: "Produktion" }).locator(".seg-b.inh").innerText()) === "Sehen");
await a.waitForTimeout(400);
await a.screenshot({ path: "/out/konto-zugriff.png" });
await a.click(".drawer-x");
await a.screenshot({ path: "/out/konten-firma.png", fullPage: true });
await a.locator(".adm-row", { hasText: "e.kaya" }).locator(".open-access").click();
await a.click(".drawer-x");
await a.locator(".adm-filter .seg-btn", { hasText: "Mit Zugriff hier" }).click();
check("account now appears under 'With access here'", (await a.locator(".adm-row", { hasText: "e.kaya" }).locator(".chip.scope", { hasText: "Vertrieb" }).count()) === 1);
await go(a, "verwaltung-gruppen");
await a.waitForSelector(".group-card");
await a.screenshot({ path: "/out/gruppen-firma.png", fullPage: true });
check("groups without access in the new company separated", (await a.locator(".sec-lab", { hasText: "Ohne Zugriff in Mustermann GmbH" }).count()) === 1);
await go(a, "verwaltung-katalog");
await a.waitForSelector(".cat-sys");
check("catalogue expandable by system", (await a.locator(".cat-sys").count()) >= 3);
await a.screenshot({ path: "/out/katalog-systeme.png" });
await a.click("#firm-switch");
await a.locator(".firm-item", { hasText: "Beispiel Holding" }).click();
await a.waitForTimeout(500);

console.log("Round 6c: sections collapse");
await go(a, "verwaltung-gruppen");
await a.waitForSelector("#group-name");
const groupForm = a.locator(".card-box", { has: a.locator("#group-name") });
await groupForm.locator(".fold-btn").waitFor({ timeout: 5000 });
check("section has a collapse button", (await groupForm.locator(".fold-btn").getAttribute("aria-expanded")) === "true");
await groupForm.locator(".fold-btn").click();
check("section collapsed", !(await a.locator("#group-name").isVisible()) && (await groupForm.locator(".fold-btn").getAttribute("aria-expanded")) === "false");
await go(a, "verwaltung-gruppen");
await a.waitForSelector(".card-box[data-folded]", { timeout: 5000 }).catch(() => {});
check("stays collapsed after reloading", !(await a.locator("#group-name").isVisible()));
await a.locator(".card-box[data-folded] > [data-fold-h]").first().click({ position: { x: 20, y: 8 } });
check("a click on the heading expands again", await a.locator("#group-name").isVisible());
await go(a, "uebersicht");
await a.waitForSelector(".tile[data-tile=ereignisse] .fold-btn", { timeout: 5000 });
await a.locator(".tile[data-tile=ereignisse] .fold-btn").click();
check("dashboard panel collapsible", !(await a.locator("#log-filter").isVisible()));
await a.screenshot({ path: "/out/abschnitte-klappen.png", fullPage: true });
await a.locator(".tile[data-tile=ereignisse] .fold-btn").click();
check("and expandable again", await a.locator("#log-filter").isVisible());

console.log("My team: manager");
const r = await session("j.roth", false);
await r.waitForSelector("#team-page", { timeout: 10000 });
check("manager starts on My team", new URL(r.url()).hash === "#team", r.url());
const navLabels = await r.locator(".rg-nav-item .rg-nav-l").allInnerTexts();
check("navigation shows only My team", navLabels.length === 1 && navLabels[0] === "Mein Team", navLabels.join(", "));
await go(r, "personen");
check("other pages lead to My team", (await r.locator("#team-page").count()) === 1);
check("team with two people", (await r.locator(".team-row").count()) === 2, String(await r.locator(".team-row").count()));
await r.screenshot({ path: "/out/mein-team.png", fullPage: true });

await r.click("#team-new");
await r.waitForSelector("#team-new-dialog");
await r.fill("#tn-name", "Klick Neu");
await r.fill("#tn-entry", new Date(Date.now() + 12 * 86400000).toISOString().slice(0, 10));
await r.fill("#tn-function", "Einkauf operativ");
await r.locator(".tn-question", { hasText: "Laptop" }).locator("input").check();
await pick(r, "#tn-like", /Markus Schulz/);
check("'like colleague' ticks rights", (await r.locator("#team-new-dialog input.kind-pick:checked").count()) > 0 && /[1-9]/.test(await r.locator(".tn-count").innerText()), await r.locator(".tn-count").innerText());
const kindHeads = await r.locator("#team-new-dialog details.kind-grp summary").allInnerTexts();
check("rights grouped by type", kindHeads.some((s) => s.includes("Ordnerberechtigungen")) && kindHeads.some((s) => s.includes("Teams und Gruppen")), kindHeads.join(" | "));
await r.fill("#tn-search", "Messe");
check("search opens the group with a hit", await r.locator("#team-new-dialog label.kind-item", { hasText: "Team Messe" }).isVisible());
check("selection stays counted while searching", /[1-9]/.test(await r.locator(".tn-count").innerText()));
await r.fill("#tn-search", "");
await r.fill("#tn-missing", "Plotter-Zugang");
await r.screenshot({ path: "/out/mein-team-eintritt.png", fullPage: true });
await r.click("#tn-submit");
check("entry reported", ...(await expectToast(r, "Eintritt gemeldet")));
check("new person in the list", (await r.locator(".team-row", { hasText: "Klick Neu" }).count()) === 1);
await r.locator(".team-row", { hasText: "Klick Neu" }).locator(".team-name").click();
await r.waitForSelector(".drawer .team-equip-row");
check("side window shows the equipment", (await r.locator(".drawer .team-equip-row", { hasText: "Laptop" }).innerText()).includes("beantragt"),
  await r.locator(".drawer .team-equip").innerText());
await r.screenshot({ path: "/out/mein-team-ausstattung.png", fullPage: true });
await r.keyboard.press("Escape");

await r.locator(".team-row", { hasText: "Markus Schulz" }).locator(".team-name").click();
await r.waitForSelector(".drawer .team-grant");
check("side window shows rights without technical details", (await r.locator(".drawer .team-grant").count()) > 0);
const drawerKinds = (await r.locator(".drawer .team-kind-h").allInnerTexts()).map((h) => h.trim());
check("rights in the side window by type", drawerKinds.length > 0 && drawerKinds.every((h) => KINDS.includes(h)), drawerKinds.join(", "));
check("role rights cannot be revoked individually", (await r.locator(".drawer .team-grant.role .team-revoke").count()) === 0);
await r.locator(".drawer .team-grant", { hasText: "Bestellungen freigeben" }).locator(".team-revoke").click();
await r.fill("#trv-reason", "Vertretung beendet");
await r.click("#trv-submit");
check("revocation requested", ...(await expectToast(r, "Entzug beantragt")));
await r.locator(".team-row", { hasText: "Markus Schulz" }).locator(".team-name").click();
await r.waitForSelector(".drawer .team-req");
check("open revocation visible on the right", (await r.locator(".drawer .team-req", { hasText: "Entzug" }).count()) === 1);
await r.click("#team-request");
await r.waitForSelector("#team-rights-dialog");
await r.fill("#tr-search", "Messe");
await r.locator("#team-rights-dialog label.kind-item", { hasText: "Team Messe" }).locator("input.kind-pick").check();
await r.fill("#tr-reason", "Messe 2027");
await r.click("#tr-submit");
check("right requested", ...(await expectToast(r, "beantragt")));
await r.locator(".team-row", { hasText: "Markus Schulz" }).locator(".team-name").click();
await r.waitForSelector(".drawer .team-req");
check("request visibly waiting", (await r.locator(".drawer .team-req", { hasText: "wartet auf" }).count()) >= 1);
await r.keyboard.press("Escape");
await r.locator(".team-row", { hasText: "Nina Vogel" }).locator(".team-name").click();
await r.waitForSelector("#team-request");
await r.click("#team-request");
await r.waitForSelector("#team-rights-dialog #tr-like");
check("request right: 'like' without the person themselves", (await r.locator("#tr-like option", { hasText: "Nina Vogel" }).count()) === 0);
await pick(r, "#tr-like", /Markus Schulz/);
check("request right: 'like' ticks rights", (await r.locator("#team-rights-dialog input.kind-pick:checked").count()) > 0);
await r.keyboard.press("Escape");
await r.locator(".team-row", { hasText: "Markus Schulz" }).locator(".team-name").click();
await r.waitForSelector(".drawer .team-req");
await r.screenshot({ path: "/out/mein-team-person.png", fullPage: true });
await r.keyboard.press("Escape");

await r.locator(".team-row", { hasText: "Nina Vogel" }).locator(".team-exit").click();
await r.waitForSelector("#team-exit-dialog");
await r.fill("#te-date", new Date(Date.now() + 20 * 86400000).toISOString().slice(0, 10));
await r.fill("#te-reason", "Eigene Kündigung");
await r.screenshot({ path: "/out/mein-team-austritt.png", fullPage: true });
await r.click("#te-submit");
check("exit reported", ...(await expectToast(r, "Austritt gemeldet")));
check("row shows exit and IT progress", /IT 0 von \d+/.test(await r.locator(".team-row", { hasText: "Nina Vogel" }).innerText()));

const pl = await session("p.lang");
const plNav = await pl.locator(".rg-nav-item .rg-nav-l").allInnerTexts();
check("manager with area: full navigation plus My team", plNav.includes("Mein Team") && plNav.includes("Personen"), plNav.join(", "));

console.log("Exit file");
const ninaId = await r.locator(".team-row", { hasText: "Nina Vogel" }).getAttribute("data-id");
await go(f, "uebersicht");
await f.click("#bell");
await f.locator(".notes-panel .note", { hasText: "Austritt gemeldet: Nina Vogel" }).first().click();
await f.waitForSelector("#offboarding-page", { timeout: 10000 });
check("bell leads to the exit file", new URL(f.url()).hash === `#austritt${ninaId}`, f.url());
const obHead = await f.locator(".ob-head").innerText();
check("file: manager, reason and progress in the header", obHead.includes("Jan Roth") && obHead.includes("Eigene Kündigung") && /\d+ von \d+/.test(obHead), obHead);
check("file: IT's list", (await f.locator("#ob-checklist .list-row").count()) > 0);
check("file: rights as preview", (await f.locator("#ob-preview .ob-preview-row").count()) > 0);
const progress = async () => Number(/(\d+) von/.exec(await f.locator(".ob-progress").innerText())[1]);
const obBefore = await progress();
await f.locator("#ob-checklist .list-row").getByRole("button", { name: "Erledigt" }).first().click();
check("item ticked off", ...(await expectToast(f, "Erledigt")));
check("progress increases", (await progress()) === obBefore + 1, String(await progress()));
await f.screenshot({ path: "/out/austrittsakte.png", fullPage: true });
await f.click("#ob-now");
await f.click("#confirm-ok");
check("carried out now", ...(await expectToast(f, "umgesetzt")));
check("then revocations as tasks", (await f.locator("#ob-tasks .list-row").count()) > 0 && (await f.locator("#ob-preview").count()) === 0);

await go(a, "verwaltung-checklisten");
await a.waitForSelector("#tpl-new");
await a.click("#tpl-new");
await a.fill("#tpl-title", "Parkplatz nötig?");
await a.check("#tpl-ask");
await a.locator(".tpl-form button[type=submit]").click();
check("question to the manager created", ...(await expectToast(a, "angelegt")));
check("template shows the marker", (await a.locator(".list-row", { hasText: "Parkplatz nötig?" }).locator(".tag", { hasText: "Frage an die Führungskraft" }).count()) === 1);
await go(r, "team");
await r.click("#team-new");
await r.waitForSelector(".tn-question");
check("new question in the entry form", (await r.locator(".tn-question", { hasText: "Parkplatz" }).count()) === 1);
await r.keyboard.press("Escape");

console.log("Standard package");
await go(a, "verwaltung-einrichtung");
await a.waitForSelector("#setup-steps");
await a.locator("#setup-steps .list-row", { hasText: "Standardpaket" }).locator("button").click();
await a.waitForSelector("#standard-dialog");
check("standard package from the setup opened in the rights catalogue", a.url().includes("verwaltung-katalog"), a.url());
const stdItem = (text) => a.locator("#standard-dialog label.kind-item", { hasText: text });
check("existing ones marked and locked",
  (await stdItem("Laptop nötig?").locator(".std-present").count()) === 1 && await stdItem("Laptop nötig?").locator("input.kind-pick").isDisabled());
await a.fill("#std-search", "Business Premium");
check("search opens the group with a hit", await stdItem("Microsoft 365 Business Premium").isVisible());
await stdItem("Microsoft 365 Business Premium").locator("input.kind-pick").check();
await a.fill("#std-search", "Monitor");
await stdItem("Monitor nötig?").locator("input.kind-pick").check();
await pick(a, "#std-device-group", "IT-Betrieb");
check("counter shows two selected", (await a.locator(".std-count").innerText()).includes("2"), await a.locator(".std-count").innerText());
await a.screenshot({ path: "/out/standardpaket.png", fullPage: true });
await a.click("#std-submit");
check("standard package adopted", ...(await expectToast(a, "2 Einträge übernommen")));
await a.fill("#std-search", "Business Premium");
check("adopted items exist afterwards", (await stdItem("Microsoft 365 Business Premium").locator(".std-present").count()) === 1);
const itOps = await a.locator("#std-device-group option").filter({ hasText: "IT-Betrieb" }).first().getAttribute("value");
check("responsible group stays visibly selected after reloading", (await a.locator("#std-device-group").inputValue()) === itOps,
  await a.locator("#std-device-group").inputValue());
await a.keyboard.press("Escape");
check("dialog closed, catalogue lists the licence",
  (await a.locator("#standard-dialog").count()) === 0 && (await a.locator(".right-row", { hasText: "Microsoft 365 Business Premium" }).count()) === 1);
// Same dialog opened again: 'responsible' is on '– none –' and must not silently send the old group along.
await a.click("#catalog-standard");
await a.waitForSelector("#standard-dialog");
await a.fill("#std-search", "Headset");
check("opened again: 'responsible' empty", (await a.locator("#std-device-group").inputValue()) === "");
await stdItem("Headset nötig?").locator("input.kind-pick").check();
await a.click("#std-submit");
check("headset adopted", ...(await expectToast(a, "1 Eintrag übernommen")));
const headset = await a.evaluate(async () => (await (await fetch("/api/admin/checklist-templates")).json()).find((t) => t.title === "Headset nötig?"));
check("after closing no old responsible group was sent along", headset && headset.group_id === null, JSON.stringify(headset));
await a.keyboard.press("Escape");
await go(a, "verwaltung-checklisten");
await a.click("#tpl-standard");
await a.waitForSelector("#standard-dialog");
check("from the checklists with open equipment", await a.locator("#standard-dialog details[open] summary", { hasText: "Ausstattung" }).isVisible());
await a.keyboard.press("Escape");

console.log("Round 7: setup wizard");
const SETUP = process.env.PAKT_SETUP || "http://bt-test-setup:8080";
const setupCode = /Setup code: (\S+)/.exec(readFileSync("/setup/setup-code.txt", "utf8"))[1];
const w = await (await browser.newContext({ viewport: { width: 1440, height: 1000 }, locale: "de-DE", colorScheme: "dark" })).newPage();
w.on("pageerror", (err) => problems.push(`Assistent (${where(w)}): ${err.message}`));
await w.goto(SETUP);
await w.waitForSelector("#setup-code");
await w.waitForTimeout(800);
check("empty instance opens the wizard", (await w.locator("#setup-start").count()) === 1);
check("notices about address and missing HTTPS", (await w.locator(".banner.warn").count()) === 2, String(await w.locator(".banner.warn").count()));
await w.screenshot({ path: "/out/assistent.png", fullPage: true });
await w.fill("#setup-code", setupCode);
await w.fill("#setup-company", "Muster AG");
await w.fill("#setup-name", "Erika Muster");
await w.fill("#setup-email", "erika@example.com");
await w.fill("#setup-user", "erika.admin");
await w.fill("#setup-password", "ein langes Passwort 7");
await w.fill("#setup-repeat", "ein anderes Passwort 7");
await w.click("#setup-start");
check("different passwords are noticed", (await w.locator(".form-error").count()) === 1);
await w.fill("#setup-repeat", "ein langes Passwort 7");
await w.click("#setup-start");
await w.waitForSelector(".setup-nav", { timeout: 15000 });
await w.screenshot({ path: "/out/assistent-passkey.png", fullPage: true });
await w.click(".setup-next");
await w.waitForSelector("#set-mail-host");
await w.fill("#set-mail-host", "mailpit");
await w.fill("#set-mail-port", "1025");
await w.selectOption("#set-mail-security", "none");
await w.fill("#set-mail-from", "pakt@example.com");
await w.click(".set-test");
await w.locator(".banner").waitFor({ timeout: 15000 });
check("mail server checked in the wizard", (await w.locator(".banner.ok").count()) === 1, await w.locator(".banner").first().innerText());
await w.screenshot({ path: "/out/assistent-mail.png", fullPage: true });
await w.click(".set-save");
await w.waitForSelector("#set-microsoft-client_id", { timeout: 10000 });
check("saving leads to the next step", (await w.locator("#set-mail-host").count()) === 0);
await w.locator(".setup-nav .linkbtn").click();
await w.click("#setup-finish");
await w.waitForSelector("#setup-card", { timeout: 15000 });
check("dashboard of the new instance with setup status", /Einrichtung zu \d+ %/.test(await w.locator("#setup-card").innerText()));
await w.screenshot({ path: "/out/assistent-dashboard.png", fullPage: true });

console.log("Round 8: every function is available");
await go(a, "verwaltung-anbindungen");
await a.waitForSelector("#agent-create", { timeout: 10000 }).catch(() => {});
check("connections: 'Create agent' button present", (await a.locator("#agent-create").count()) === 1);
check("API key button present", (await a.locator("#token-create").count()) === 1);
await go(a, "abgleich");
await a.waitForSelector(".page-title, h1", { timeout: 10000 }).catch(() => {});
check("reconciliation page opens", (await a.locator("h1").count()) >= 1);
await go(a, "verwaltung-uebernahme");
await a.waitForSelector("h1", { timeout: 10000 }).catch(() => {});
check("adoption page opens", (await a.locator("h1").count()) >= 1);
await go(a, "personen");
await a.waitForSelector("#person-create");
check("'Create person' is active, without a person limit", (await a.locator("#person-create").isEnabled()) && (await a.locator("#limit-note").count()) === 0);

check("no console errors (CSP, panics)", problems.length === 0, problems.join(" | "));
await browser.close();
console.log(`\n${passed} passed, ${failed.length} failed`);
process.exit(failed.length ? 1 : 0);
