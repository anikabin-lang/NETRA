// Accessibility audit of every NETRA web page against a RUNNING stack (Next.js → netra-server on the TEST database).
// axe-core (WCAG 2.0/2.1/2.2 A + AA rules) on each page and state, plus keyboard, focus-visibility, live-region and
// 390 px reflow checks. All records are TEST FIXTURES (synthetic names, `.example` domains).
//   NETRA_PUPPETEER_CORE=/path/to/puppeteer-core OUT=/tmp/a11y node e2e/a11y-e2e.mjs
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.NETRA_PUPPETEER_CORE || "puppeteer-core");
const AXE = fs.readFileSync(require.resolve("axe-core/axe.min.js"), "utf8");
const BASE = process.env.BASE_URL || "http://127.0.0.1:3000";
const OUT = path.resolve(process.env.OUT || "e2e-out/a11y");
fs.mkdirSync(OUT, { recursive: true });
const RUN = Date.now();
const PASSWORD = "correct horse battery staple";
const results = [];
const audits = [];
const check = (name, ok, detail = "") => {
  results.push({ name, ok: !!ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? " — " + String(detail).slice(0, 400) : ""}`);
};
const settle = (ms = 700) => new Promise((r) => setTimeout(r, ms));

async function api(user, method, p, body) {
  const headers = { Origin: BASE, Accept: "application/json" };
  if (user) Object.assign(headers, { Cookie: user.cookie, "X-CSRF-Token": user.csrf });
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(`${BASE}/netra-api/api/v1${p}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json = null;
  try { json = JSON.parse(text); } catch { json = text; }
  return { status: res.status, json, headers: res.headers };
}

const browser = await puppeteer.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });

/** Run axe on the current page state; serious/critical violations fail the check, others are recorded. */
async function axe(page, label) {
  await page.evaluate(AXE);
  const r = await page.evaluate(async () =>
    await axe.run(document, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] } }),
  );
  const violations = r.violations.map((v) => ({ id: v.id, impact: v.impact, help: v.help, nodes: v.nodes.length, targets: v.nodes.slice(0, 3).map((n) => n.target.join(" ")) }));
  audits.push({ page: label, url: page.url(), passes: r.passes.length, incomplete: r.incomplete.map((v) => ({ id: v.id, nodes: v.nodes.length })), violations });
  const blocking = violations.filter((v) => v.impact === "serious" || v.impact === "critical");
  check(`axe ${label}: no serious/critical violations (${r.passes.length} rules passed, ${violations.length} violation types)`, blocking.length === 0,
    violations.map((v) => `${v.impact}:${v.id}×${v.nodes} [${v.targets.join(" | ")}]`).join("; "));
}

/** Tab through the page; every focused element must have an accessible name and a visible focus indicator. */
async function keyboardWalk(page, label, steps = 25) {
  await page.evaluate(() => { document.activeElement?.blur?.(); window.scrollTo(0, 0); });
  const seen = [];
  const problems = [];
  for (let i = 0; i < steps; i++) {
    await page.keyboard.press("Tab");
    const info = await page.evaluate(() => {
      const el = document.activeElement;
      if (!el || el === document.body) return null;
      const cs = getComputedStyle(el);
      const visible = (cs.outlineStyle !== "none" && parseFloat(cs.outlineWidth) > 0) || (cs.boxShadow && cs.boxShadow !== "none");
      const name = (el.getAttribute("aria-label") || el.labels?.[0]?.innerText || el.innerText || el.getAttribute("title") || el.getAttribute("placeholder") || "").trim();
      return { tag: el.tagName.toLowerCase(), name: name.slice(0, 40), visible, id: el.id };
    });
    if (!info) continue;
    seen.push(`${info.tag}:${info.name || info.id}`);
    if (!info.visible) problems.push(`no visible focus on ${info.tag} "${info.name}"`);
    if (!info.name && !info.id) problems.push(`unnamed ${info.tag}`);
  }
  check(`keyboard ${label}: Tab reaches ${new Set(seen).size} controls, all named with visible focus`, seen.length > 0 && problems.length === 0, problems.slice(0, 5).join("; ") || seen.slice(0, 8).join(", "));
}

async function reflow(page, label) {
  await page.setViewport({ width: 390, height: 844 });
  await settle(400);
  const over = await page.evaluate(() => document.scrollingElement.scrollWidth - window.innerWidth);
  check(`reflow ${label}: no horizontal page scroll at 390 px`, over <= 1, `overflow ${over}px`);
  await page.screenshot({ path: path.join(OUT, `${label.replace(/\W+/g, "-")}-390.png`) });
  await page.setViewport({ width: 1366, height: 1000 });
  await settle(300);
}

async function landmarks(page, label) {
  const s = await page.evaluate(() => ({
    main: document.querySelectorAll("main, [role=main]").length,
    h1: document.querySelectorAll("h1").length,
    lang: document.documentElement.lang,
    title: document.title,
  }));
  check(`structure ${label}: one <main>, ≥1 <h1>, lang and title set`, s.main === 1 && s.h1 >= 1 && !!s.lang && !!s.title, JSON.stringify(s));
}

try {
  // ---------------- anonymous pages
  const anon = await (await browser.createBrowserContext()).newPage();
  await anon.setViewport({ width: 1366, height: 1000 });
  for (const p of ["/login", "/register"]) {
    await anon.goto(BASE + p, { waitUntil: "networkidle0" });
    await landmarks(anon, p);
    await axe(anon, p);
    await keyboardWalk(anon, p, 10);
    await reflow(anon, p);
  }
  // Form errors are announced and tied to their fields.
  await anon.goto(BASE + "/login", { waitUntil: "networkidle0" });
  await anon.type("#email", "nobody@test.netra.example");
  await anon.type("#password", "wrong password value");
  await anon.keyboard.press("Enter"); // keyboard-only submit
  await settle(1500);
  const err = await anon.evaluate(() => [...document.querySelectorAll("[role=alert]")].map((e) => e.innerText).join(" | "));
  check("login: failed sign-in is announced in an alert region after keyboard-only submit", err.length > 0, err);
  await axe(anon, "/login (error state)");

  // ---------------- signed-in pages (TEST FIXTURE owner)
  const reg = await api(null, "POST", "/auth/register", {
    name: "[TEST FIXTURE] A11y Owner", email: `a11y-${RUN}@test.netra.example`, password: PASSWORD,
    business: { business_name: `[TEST FIXTURE] A11y Traders ${RUN}`, business_type: "private_limited" },
  });
  if (reg.status !== 201) throw new Error(`register: ${reg.status}`);
  const owner = { cookie: reg.headers.get("set-cookie").split(";")[0], csrf: reg.json.csrf_token };
  const B = reg.json.memberships[0].business_id;
  const v = await api(owner, "POST", `/businesses/${B}/vendors`, { legal_name: `[TEST FIXTURE] A11y Steel ${RUN}`, vendor_code: "A11Y-1", contact_email: "accounts@a11ysteel.example" });
  const V = v.json.id;
  await api(owner, "POST", `/businesses/${B}/vendors/${V}/domains`, { domain: "a11ysteel.example" });

  const ctx = await browser.createBrowserContext();
  const page = await ctx.newPage();
  await page.setViewport({ width: 1366, height: 1000 });
  const [cn, cv] = owner.cookie.split("=");
  await page.setCookie({ name: cn, value: cv, url: BASE });

  const pages = [
    ["dashboard", "/"],
    ["workspace", `/businesses/${B}`],
    ["vendor directory", `/businesses/${B}/vendors`],
    ["vendor detail", `/businesses/${B}/vendors/${V}`],
    ["approval inbox", `/businesses/${B}/approvals`],
    ["message check", `/businesses/${B}/check`],
  ];
  for (const [label, p] of pages) {
    await page.goto(BASE + p, { waitUntil: "networkidle0" });
    await settle();
    await landmarks(page, label);
    await axe(page, label);
    await keyboardWalk(page, label);
    await reflow(page, label);
  }

  // Add-vendor form open.
  await page.goto(`${BASE}/businesses/${B}/vendors`, { waitUntil: "networkidle0" });
  await page.click("[data-testid=add-vendor-toggle]");
  await settle();
  await axe(page, "add vendor form");

  // Every vendor-detail tab.
  await page.goto(`${BASE}/businesses/${B}/vendors/${V}`, { waitUntil: "networkidle0" });
  await settle();
  const tabs = await page.$$eval("[role=tab]", (els) => els.map((e) => e.innerText.trim()));
  for (let i = 0; i < tabs.length; i++) {
    await page.evaluate((idx) => document.querySelectorAll("[role=tab]")[idx].click(), i);
    await settle(500);
    await axe(page, `vendor tab "${tabs[i]}"`);
  }

  // Message check: submit with the keyboard and audit the result view (business context renders without the model).
  await page.goto(`${BASE}/businesses/${B}/check`, { waitUntil: "networkidle0" });
  await settle();
  const ta = await page.$("textarea");
  if (ta) {
    await ta.focus();
    await page.keyboard.type("[TEST FIXTURE] Our bank account has changed. Please pay the pending invoice to the new account today. Regards, accounts@a11ysteel-pay.example");
    await page.evaluate(() => [...document.querySelectorAll("button")].find((b) => /check/i.test(b.innerText) && b.type === "submit")?.click());
    await settle(3000);
    await axe(page, "message check result");
    const live = await page.evaluate(() => [...document.querySelectorAll("[aria-live], [role=status], [role=alert]")].map((e) => e.textContent.trim()).filter(Boolean).join(" | "));
    check("message check: completion (or failure) is announced through a status/alert region", /complete|error|unavailable|failed|could not/i.test(live), live);
  } else {
    check("message check: textarea present", false);
  }
  // Upload-evidence mode.
  const switched = await page.evaluate(() => {
    const b = [...document.querySelectorAll("button, [role=tab]")].find((e) => /upload|evidence|document/i.test(e.innerText));
    if (b) b.click();
    return !!b;
  });
  await settle();
  if (switched) {
    await axe(page, "upload evidence");
    const fileLabelled = await page.evaluate(() => [...document.querySelectorAll("input[type=file]")].every((i) => i.labels?.length || i.getAttribute("aria-label")));
    check("upload evidence: file input has a label", fileLabelled);
  }
} catch (e) {
  check("a11y run completed without error", false, e.stack);
} finally {
  await browser.close();
  fs.writeFileSync(path.join(OUT, "a11y-results.json"), JSON.stringify({ results, audits }, null, 2));
  const failed = results.filter((r) => !r.ok).length;
  console.log(`\n${results.length - failed}/${results.length} checks passed`);
  process.exit(failed ? 1 : 0);
}
