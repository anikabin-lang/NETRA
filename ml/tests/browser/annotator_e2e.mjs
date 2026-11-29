// Real-browser end-to-end test of the calibration workflow (offline annotation page + Python tooling).
//
//   NETRA_PUPPETEER_CORE=/path/to/node_modules/puppeteer-core node ml/tests/browser/annotator_e2e.mjs
//
// puppeteer-core is NOT a project dependency: point NETRA_PUPPETEER_CORE at any local copy. Chrome is the
// installed Google Chrome (override with CHROME_PATH). Everything runs in a temporary directory built from
// the v2 drafts; the labels typed here are TEST INPUT ONLY and are never imported into ml/calibration/.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";

const ML = path.resolve(path.dirname(new URL(import.meta.url).pathname), "..", "..");
const PY = path.join(ML, ".venv/bin/python");
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.NETRA_PUPPETEER_CORE || "puppeteer-core");
const CHROME = process.env.CHROME_PATH || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const TAX = JSON.parse(fs.readFileSync(path.join(ML, "netra_gold/taxonomy_v2.json"), "utf8"));
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), "netra-annot-e2e-"));
const batch = path.join(tmp, "calib-e2e");
const results = [];
const check = (name, ok, detail = "") => { results.push({ name, ok: !!ok, detail }); console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? " — " + detail : ""}`); };
const py = (...args) => execFileSync(PY, ["-m", "netra_gold.calibration", ...args], { cwd: ML, encoding: "utf8", stdio: ["ignore", "pipe", "pipe"] });
const pyFails = (...args) => { try { py(...args); return null; } catch (e) { return String(e.stderr || e.message); } };

py("select", "--drafts", "gold/drafts/nfmd-v2-drafts.jsonl", "--batch-dir", batch);
py("packets", "--batch-dir", batch);
const packet = who => "file://" + path.join(batch, "packets", who, "annotate.html");
const tasksOf = who => fs.readFileSync(path.join(batch, "packets", who, "tasks.jsonl"), "utf8").trim().split("\n").map(JSON.parse);

// Deterministic TEST labels (not proposals, not human judgements).
const anomalies = TAX.context_anomalies.map(a => a.id);
function testLabel(who, k) {
  const flip = who === "REVIEWER_02" && k % 4 === 0;
  return {
    intent: TAX.intents[(k + (flip ? 1 : 0)) % TAX.intents.length].id,
    indicators: k % 5 === 0 ? [] : [TAX.indicators[k % 10].id],
    ctx: Object.fromEntries(anomalies.map((a, j) => [a, TAX.context_anomaly_values[(k + j + (flip && j === 0 ? 1 : 0)) % 3]])),
    case_assessment: TAX.case_assessments[k % 4].id, scenario: TAX.scenarios[k % 9].id,
    context_sufficient: k % 3 ? "yes" : "no", notes: `TEST note ${who === "REVIEWER_02" ? "b" : "a"}${k}`, unclear: k === 7,
  };
}
async function fill(page, l) {
  await page.click(`input[name=intent][value="${l.intent}"]`);
  for (const i of l.indicators) await page.click(`input[name=indicators][value="${i}"]`);
  for (const [a, v] of Object.entries(l.ctx)) await page.select(`select[name="ctx:${a}"]`, v);
  await page.click(`input[name=case_assessment][value="${l.case_assessment}"]`);
  await page.click(`input[name=scenario][value="${l.scenario}"]`);
  await page.click(`input[name=context_sufficient][value="${l.context_sufficient}"]`);
  await page.type("textarea[name=notes]", l.notes);
  if (l.unclear) { await page.click("input[name=unclear_flag]"); await page.type("textarea[name=unclear_note]", "TEST: unclear whether urgency is justified"); }
}
async function open(browser, url, dl) {
  const page = await browser.newPage();
  const alerts = [];
  page.on("dialog", d => { alerts.push(d.message()); d.accept(); });
  const cdp = await page.target().createCDPSession();
  await cdp.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: dl });
  const errors = [];
  page.on("pageerror", e => errors.push(String(e)));
  page.on("request", r => { if (!r.url().startsWith("file:") && !r.url().startsWith("blob:") && !r.url().startsWith("data:")) errors.push("network:" + r.url()); });
  await page.goto(url);
  return { page, alerts, errors };
}
const text = (page, sel) => page.$eval(sel, e => e.textContent);
async function waitFile(dir, name, ms = 5000) {
  const p = path.join(dir, name);
  for (let t = 0; t < ms; t += 100) { if (fs.existsSync(p) && fs.statSync(p).size > 0) return p; await new Promise(r => setTimeout(r, 100)); }
  return null;
}

async function review(who, profile, { resumeAt = null } = {}) {
  const dl = path.join(tmp, "dl-" + who); fs.mkdirSync(dl, { recursive: true });
  const browser = await puppeteer.launch({ executablePath: CHROME, headless: true, userDataDir: profile, args: ["--allow-file-access-from-files"] });
  let { page, alerts, errors } = await open(browser, packet(who), dl);
  const tasks = tasksOf(who);
  if (who === "REVIEWER_01") {
    check("renders packet title and locked reviewer id", (await text(page, "#title")).includes(who) && await page.$eval("#ann", e => e.readOnly && e.value) === who);
    check("shows all records in the navigator", (await page.$$("#nav button")).length === tasks.length, `${tasks.length} records`);
    check("first record body matches packet", (await text(page, "#body")) === tasks[0].message.body);
    const html = await page.content();
    check("no proposed labels / family names / draft ids in DOM", !/proposed_labels|suggested_labels|scenario_family|BANKCHG|EXEC-FRAUD|nfmd-v2-0|"verified"/.test(html));
    check("file picker hidden in packet mode", await page.$eval("#fileWrap", e => e.hidden));
    await page.click("#dl");
    check("download blocked while incomplete", alerts.some(a => a.startsWith("Not downloaded")) && !fs.readdirSync(dl).length);
    await page.click(`input[name=intent][value="${TAX.intents[0].id}"]`);
    check("missing-field detection lists remaining fields", (await text(page, "#missing")).includes("case_assessment") && (await text(page, "#missing")).includes("ctx:unknown_beneficiary"));
    await page.click('input[name=indicators][value="insufficient_evidence"]');
    await page.click('input[name=indicators][value="artificial_urgency"]');
    check("insufficient_evidence exclusivity enforced", (await text(page, "#missing")).includes("insufficient_evidence must be the only indicator"));
    await page.click('input[name=indicators][value="insufficient_evidence"]');
    await page.click('input[name=indicators][value="artificial_urgency"]');
    await page.click("input[name=unclear_flag]");
    check("unclear flag requires a note", (await text(page, "#missing")).includes("unclear_note"));
    await page.click("input[name=unclear_flag]");
    await page.evaluate(() => document.getElementById("form").reset());
    await page.evaluate(() => document.getElementById("form").dispatchEvent(new Event("change")));
  }
  for (let k = 0; k < tasks.length; k++) {
    if (resumeAt !== null && k === resumeAt) {
      await page.reload();
      const done = await text(page, "#pos");
      check("save and resume after reload", done === `complete ${resumeAt} / ${tasks.length}`, done);
      await page.click(`#nav button[data-k="${k}"]`);
    }
    await fill(page, testLabel(who, k));
    if (k < tasks.length - 1) await page.click("#next");
  }
  if (resumeAt !== null) {
    await page.click('#nav button[data-k="1"]');
    const l = testLabel(who, 1);
    const got = await page.evaluate(() => ({ intent: new FormData(document.getElementById("form")).get("intent"), notes: document.querySelector("textarea[name=notes]").value }));
    check("resumed record re-fills saved answers", got.intent === l.intent && got.notes === l.notes, JSON.stringify(got));
  }
  check(`${who}: all records complete`, (await text(page, "#pos")) === `complete ${tasks.length} / ${tasks.length}`);
  await page.click("#dl");
  const file = await waitFile(dl, `submission-${who}.jsonl`);
  check(`${who}: submission downloaded`, !!file);
  check(`${who}: no page errors or network requests`, !errors.length, errors.join("; "));
  await browser.close();
  return file;
}

try {
  const p1 = path.join(tmp, "profile-1");
  const sub1 = await review("REVIEWER_01", p1, { resumeAt: 10 });
  const rows = fs.readFileSync(sub1, "utf8").trim().split("\n").map(JSON.parse);
  check("export has one line per record with reviewer and packet id", rows.length === 30 && rows.every(r => r.annotator_id === "REVIEWER_01" && r.packet_id === "calib-e2e-REVIEWER_01"));

  // Isolation: REVIEWER_02's packet opened in the SAME browser profile shows none of REVIEWER_01's answers.
  {
    const b = await puppeteer.launch({ executablePath: CHROME, headless: true, userDataDir: p1, args: ["--allow-file-access-from-files"] });
    const { page } = await open(b, packet("REVIEWER_02"), tmp);
    check("reviewer isolation: other packet starts empty in same profile", (await text(page, "#pos")) === "complete 0 / 30");
    await b.close();
  }
  check("adjudication refused before both reviews", (pyFails("adjudication-packet", "--batch-dir", batch) || "").includes("both independent reviews"));
  py("import", "--batch-dir", batch, "--reviewer", "REVIEWER_01", "--submission", sub1);
  check("duplicate submission refused", (pyFails("import", "--batch-dir", batch, "--reviewer", "REVIEWER_01", "--submission", sub1) || "").includes("already submitted"));
  check("submission under another reviewer's id refused", (pyFails("import", "--batch-dir", batch, "--reviewer", "REVIEWER_02", "--submission", sub1) || "").includes("not REVIEWER_02"));
  const sub2 = await review("REVIEWER_02", path.join(tmp, "profile-2"));
  const partial = path.join(tmp, "partial.jsonl");
  fs.writeFileSync(partial, fs.readFileSync(sub2, "utf8").trim().split("\n").slice(0, 25).join("\n") + "\n");
  check("incomplete re-import refused", (pyFails("import", "--batch-dir", batch, "--reviewer", "REVIEWER_02", "--submission", partial) || "").includes("incomplete submission"));
  const dup = path.join(tmp, "dup.jsonl");
  const l2 = fs.readFileSync(sub2, "utf8").trim().split("\n");
  fs.writeFileSync(dup, [...l2, l2[0]].join("\n") + "\n");
  check("duplicate records in a submission refused", (pyFails("import", "--batch-dir", batch, "--reviewer", "REVIEWER_02", "--submission", dup) || "").includes("duplicate records"));
  py("import", "--batch-dir", batch, "--reviewer", "REVIEWER_02", "--submission", sub2);
  const adj = JSON.parse(py("adjudication-packet", "--batch-dir", batch));
  check("disagreements identified", adj.disagreements > 0 && adj.disagreements + adj.gold_by_agreement === 30, JSON.stringify(adj));

  // Adjudicator: only disagreement records, both reviews visible as A/B, no proposals.
  const dl = path.join(tmp, "dl-adj"); fs.mkdirSync(dl);
  const b = await puppeteer.launch({ executablePath: CHROME, headless: true, userDataDir: path.join(tmp, "profile-3"), args: ["--allow-file-access-from-files"] });
  const { page, errors } = await open(b, packet("ADJUDICATOR_01"), dl);
  const atasks = tasksOf("ADJUDICATOR_01");
  check("adjudicator sees only disagreement records", (await page.$$("#nav button")).length === adj.disagreements && atasks.length === adj.disagreements);
  check("adjudicator sees both reviews as Review A/B", (await text(page, "#reviews")).includes("Review A") && (await text(page, "#reviews")).includes("Review B") && (await text(page, "#reviews")).includes("≠"));
  check("adjudication page carries no proposals or reviewer ids", !/proposed_labels|suggested_labels|REVIEWER_0|nfmd-v2-0/.test(await page.content()));
  for (let k = 0; k < atasks.length; k++) { await fill(page, testLabel("REVIEWER_01", 0 + k)); if (k < atasks.length - 1) await page.click("#next"); }
  await page.click("#dl");
  const subA = await waitFile(dl, "adjudication-ADJUDICATOR_01.jsonl");
  check("adjudication downloaded", !!subA);
  check("adjudication page: no errors or network", !errors.length, errors.join("; "));
  await b.close();
  const before = fs.readFileSync(path.join(batch, "pool.jsonl"), "utf8").trim().split("\n").map(JSON.parse);
  py("adjudicate", "--batch-dir", batch, "--adjudicator", "ADJUDICATOR_01", "--submission", subA);
  const after = fs.readFileSync(path.join(batch, "pool.jsonl"), "utf8").trim().split("\n").map(JSON.parse);
  check("original reviewer annotations preserved after adjudication",
    before.every((r, k) => JSON.stringify(r.annotations) === JSON.stringify(after[k].annotations)));
  check("adjudication recorded separately", after.filter(r => r.gold?.decided_by === "adjudication" && r.adjudication_detail).length === adj.disagreements);
  check("second adjudication refused", (pyFails("adjudicate", "--batch-dir", batch, "--adjudicator", "ADJUDICATOR_01", "--submission", subA) || "").includes("already imported"));
  py("report", "--batch-dir", batch);
  const rep = JSON.parse(fs.readFileSync(path.join(batch, "quality_report.json"), "utf8"));
  check("quality report computed from imported submissions", rep.single_label_heads?.intent?.disagreements >= 1 && rep.adjudication.adjudicated === adj.disagreements);
  const log = fs.readFileSync(path.join(batch, "AUDIT_LOG.jsonl"), "utf8").trim().split("\n").map(JSON.parse).map(e => e.op);
  check("audit history records every step", ["select", "packets", "import_review", "adjudication_packet", "import_adjudication", "report"].every(op => log.includes(op)), log.join(","));
} catch (e) {
  check("unexpected error", false, String(e && e.stack || e));
}
const failed = results.filter(r => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} checks passed (temp dir ${tmp}; TEST labels only, nothing imported into ml/calibration)`);
process.exit(failed.length ? 1 : 0);
