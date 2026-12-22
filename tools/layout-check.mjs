// Layout check: opens every main page at several window widths and looks for what a person would see as broken:
// texts and controls lying on top of each other, texts cut off without "…", table heads that do not stand above their
// columns, and pages that scroll sideways. Runs like the click test in the Playwright container (tools/check.sh layout).
// Result: list of faults, a picture of every faulty page in /out/layout-*.png; exit 1 if there are any.
import { chromium } from "playwright";
import { readFileSync } from "node:fs";

const BASE = process.env.PAKT_BASE || "http://localhost:8080";
const password = readFileSync("/data/initial-credentials.txt", "utf8").split("\n").map((l) => l.trim().split(/\s+/)).find((p) => p[0] === "admin")[1];
const WIDTHS = [1024, 1280, 1366, 1440, 1920];

/// Runs in the page. Returns short descriptions, one per fault.
function inspect() {
  const faults = new Set();
  const name = (el) => `<${el.tagName.toLowerCase()}${el.id ? `#${el.id}` : ""}${el.classList.length ? `.${[...el.classList].join(".")}` : ""}>`;
  const short = (text) => text.replace(/\s+/g, " ").trim().slice(0, 40);
  if (document.documentElement.scrollWidth > innerWidth) faults.add(`page scrolls sideways (${document.documentElement.scrollWidth} px)`);

  // Things in different layers (sticky heads, menus, badges) may lie on top of each other, things in one layer may not.
  const layerOf = (el) => {
    for (let at = el; at; at = at.parentElement) if (getComputedStyle(at).position.match(/fixed|sticky|absolute/)) return at;
    return document.body;
  };
  // Part of a box that scrolling and clipping parents leave visible.
  const visiblePart = (el, box) => {
    const part = { left: box.left, right: box.right, top: box.top, bottom: box.bottom, cut: null };
    for (let at = el; at && at !== document.documentElement; at = at.parentElement) {
      const style = getComputedStyle(at);
      if (style.overflowX === "visible" && style.overflowY === "visible") continue;
      const edge = at.getBoundingClientRect();
      if (box.right > edge.right + 1.5 && style.overflowX.match(/hidden|clip/) && style.textOverflow !== "ellipsis") part.cut = at;
      if (box.bottom > edge.bottom + 3 && box.top < edge.bottom - 3 && style.overflowY.match(/hidden|clip/) && style.webkitLineClamp === "none") part.cut = at;
      part.left = Math.max(part.left, edge.left);
      part.right = Math.min(part.right, edge.right);
      part.top = Math.max(part.top, edge.top);
      part.bottom = Math.min(part.bottom, edge.bottom);
    }
    return part;
  };
  const items = [];
  const walker = document.createTreeWalker(document.querySelector(".app"), NodeFilter.SHOW_TEXT);
  while (walker.nextNode()) {
    const text = walker.currentNode.data;
    const el = walker.currentNode.parentElement;
    if (!text.trim() || el.closest("svg, select, option, .sr, .skip-link, script, style, textarea") || !el.checkVisibility({ visibilityProperty: true, opacityProperty: true })) continue;
    const range = document.createRange();
    range.selectNodeContents(walker.currentNode);
    for (const box of range.getClientRects()) {
      if (box.width < 2 || box.height < 2) continue;
      const part = visiblePart(el, box);
      if (part.right - part.left < 2 || part.bottom - part.top < 2) continue;
      if (part.cut) faults.add(`text cut off: "${short(text)}" in ${name(part.cut)}`);
      // Letters fill only the middle of their line.
      const inset = (part.bottom - part.top) * 0.25;
      items.push({ el, label: `"${short(text)}"`, left: part.left, right: part.right, top: part.top + inset, bottom: part.bottom - inset });
    }
  }
  for (const el of document.querySelectorAll(".app button, .app .tag, .app .chip, .app input, .app select, .app textarea")) {
    if (!el.checkVisibility({ visibilityProperty: true, opacityProperty: true }) || el.closest(".sr, .skip-link") || el.matches(".amenu-scrim")) continue;
    const box = el.getBoundingClientRect();
    if (box.width < 2 || box.height < 2) continue;
    const part = visiblePart(el, box);
    if (part.right - part.left < 2 || part.bottom - part.top < 2) continue;
    items.push({ el, label: `${name(el)} "${short(el.innerText || el.value || "")}"`, left: part.left, right: part.right, top: part.top, bottom: part.bottom });
  }
  for (const item of items) item.layer = layerOf(item.el);
  items.sort((a, b) => a.top - b.top);
  for (let i = 0; i < items.length; i++) {
    const a = items[i];
    for (let j = i + 1; j < items.length && items[j].top < a.bottom - 2; j++) {
      const b = items[j];
      if (a.layer !== b.layer || a.el === b.el || a.el.contains(b.el) || b.el.contains(a.el)) continue;
      const wide = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const high = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
      if (wide > 2 && high > 2) faults.add(`on top of each other: ${a.label} and ${b.label}`);
    }
  }

  // The head of a table reaches as far as its rows.
  for (const table of document.querySelectorAll("table:has(> thead):has(> tbody > tr)")) {
    if (!table.checkVisibility()) continue;
    const end = (row) => Math.max(...[...row.children].filter((cell) => getComputedStyle(cell).position !== "absolute").map((cell) => cell.getBoundingClientRect().right));
    const off = end(table.tBodies[0].rows[0]) - end(table.tHead.rows[0]);
    if (off > 1.5) faults.add(`head of the table "${short(table.tHead.innerText)}" ends ${Math.round(off)} px before its rows`);
  }
  // A head is one line, and every title stands exactly above its column.
  for (const head of document.querySelectorAll(".adm-head, .task-head")) {
    const cells = [...head.children].filter((cell) => cell.checkVisibility()).map((cell) => cell.getBoundingClientRect());
    if (cells.some((cell) => cell.top >= Math.min(...cells.map((other) => other.bottom)))) faults.add(`head in several lines: "${short(head.innerText)}"`);
    const row = head.nextElementSibling;
    if (!row || !head.checkVisibility() || row.children.length < head.children.length) continue;
    [...head.children].forEach((cell, i) => {
      if (!cell.checkVisibility() || i === head.children.length - 1) return;
      const off = Math.abs(cell.getBoundingClientRect().left - row.children[i].getBoundingClientRect().left);
      if (off > 1.5) faults.add(`head "${short(cell.innerText)}" is ${Math.round(off)} px beside its column`);
    });
  }
  return [...faults];
}

const openGroups = (page) => page.evaluate(() => document.querySelectorAll("details.pgrp:not([open])").forEach((d) => { d.open = true; }));
const PAGES = [
  ["uebersicht"], ["aufgaben", openGroups], ["antraege"], ["personen"], ["rollen"], ["ausstattung"],
  ["umsetzung?auswahl=alle", openGroups], ["umsetzung?auswahl=offen", openGroups], ["abgleich"], ["berichte"], ["berichte?teil=rezertifizierung"], ["berichte?teil=kosten"], ["berichte?teil=protokoll"],
  ["verwaltung-bereiche"], ["verwaltung-konten", (page) => page.locator(".adm-filter .seg-btn", { hasText: /Alle Konten|All accounts/ }).click()],
  ["verwaltung-gruppen"], ["verwaltung-katalog"],
  ["verwaltung-katalog", (page) => page.locator(".adm-table .btn", { hasText: /Bearbeiten|Edit/ }).first().click(), "form"],
  ["verwaltung-checklisten"], ["verwaltung-uebernahme"], ["verwaltung-bestaetigungen"], ["verwaltung-protokoll"], ["verwaltung-anbindungen"], ["verwaltung-import"],
  ["verwaltung-einstellungen"], ["verwaltung-betrieb"], ["verwaltung-einrichtung"], ["konto"], ["konto?teil=sicherheit"],
  ["katalog", async (page) => {
    await page.click("#shop-person");
    await page.fill("#shop-person", "Elif Kaya");
    await page.locator("[role=option]", { hasText: "Elif Kaya" }).first().click();
    await page.locator(".shop-pick").first().click();
  }],
];

const browser = await chromium.launch();
const context = await browser.newContext({ viewport: { width: 1440, height: 900 }, colorScheme: "light", locale: "de-DE", reducedMotion: "reduce" });
const login = await context.newPage();
await login.goto(`${BASE}/`);
await login.fill("#login-user", "admin");
await login.fill("#login-password", password);
await login.click("button[type=submit]");
await login.waitForSelector(".rg");
const persons = await login.evaluate(async () => (await (await fetch("/api/persons")).json()));
const requests = await login.evaluate(async () => (await (await fetch("/api/requests")).json()));
const personId = (name) => persons.find((p) => p.name === name).id;
PAGES.push([`person${personId("Jonas Weber")}`], [`person${personId("Anna Becker")}`], [`austritt${personId("Lea Hoffmann")}`], [`antrag${requests.find((r) => r.conflict).id}`]);

let faulty = 0;
let checked = 0;
async function worker(language, queue) {
  const page = await context.newPage();
  for (let next = queue.shift(); next; next = queue.shift()) {
    const [hash, prepare, note] = next;
    const label = `${language}: ${note ? `${hash}, ${note}` : hash}`;
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${BASE}/#${hash}`);
    await page.reload();
    await page.waitForSelector(`html[lang=${language}] .rg-content > *`);
    await page.waitForFunction(() => !document.querySelector("#inhalt .loading"), null, { timeout: 15000 }).catch(() => {});
    await page.waitForTimeout(600);
    await page.evaluate(() => document.fonts.ready);
    try {
      if (prepare) await prepare(page);
    } catch (err) {
      faulty++;
      console.log(`  FAIL ${label}: could not be prepared (${err.message.split("\n")[0]})`);
      continue;
    }
    for (const width of WIDTHS) {
      await page.setViewportSize({ width, height: 900 });
      await page.waitForTimeout(250);
      const faults = await page.evaluate(inspect);
      checked++;
      if (!faults.length) continue;
      faulty++;
      console.log(`  FAIL ${label} at ${width} px: ${faults.length}\n${faults.slice(0, 6).map((f) => `         ${f}`).join("\n")}`);
      await page.screenshot({ path: `/out/layout-${label.replace(/[^a-z0-9]+/g, "-")}-${width}.png` });
    }
  }
  await page.close();
}
// Texts differ in length, so both languages; the language belongs to the account.
for (const language of ["en", "de"]) {
  await login.evaluate(async (language) => {
    const csrf = (await (await fetch("/api/session")).json()).csrf;
    await fetch("/api/me/language", { method: "POST", headers: { "Content-Type": "application/json", "X-CSRF-Token": csrf }, body: JSON.stringify({ language }) });
    localStorage.setItem("pakt-lang", language);
  }, language);
  const queue = [...PAGES];
  await Promise.all([worker(language, queue), worker(language, queue), worker(language, queue)]);
}
await browser.close();
console.log(`\n${checked} views checked, ${faulty} with faults`);
process.exit(faulty ? 1 : 0);
