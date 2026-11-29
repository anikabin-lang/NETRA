// Live end-to-end check of the evidence + message advisory flow against a RUNNING stack (Next.js on :3000,
// netra-server, NETRA-BEC worker, document worker). Real inference; inputs are synthetic test fixtures.
//   NETRA_PUPPETEER_CORE=/path/to/puppeteer-core FIXTURES=../ml/doc/fixtures/generated OUT=/tmp/e2e node e2e/evidence-e2e.mjs
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.NETRA_PUPPETEER_CORE || "puppeteer-core");
const BASE = process.env.BASE_URL || "http://127.0.0.1:3000";
const FX = path.resolve(process.env.FIXTURES);
const OUT = path.resolve(process.env.OUT || "e2e-out");
fs.mkdirSync(OUT, { recursive: true });
const results = [];
const check = (name, ok, detail = "") => { results.push({ name, ok: !!ok, detail }); console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? " — " + detail : ""}`); };
const browser = await puppeteer.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const page = await browser.newPage();
await page.setViewport({ width: 1280, height: 1000 });
const email = `e2e-evidence-${Date.now()}@test.netra.example`;
try {
  await page.goto(`${BASE}/register`, { waitUntil: "networkidle0" });
  await page.type("#name", "E2E Evidence Tester");
  await page.type("#email", email);
  await page.type("#password", "correct horse battery staple");
  await page.type("#confirmPassword", "correct horse battery staple");
  const biz = await page.$("#businessName");
  if (biz) await page.type("#businessName", "Synthetic Test Traders");
  await Promise.all([page.waitForNavigation({ waitUntil: "networkidle0" }), page.click("button[type=submit]")]);
  await page.waitForSelector("a[href^='/businesses/']", { timeout: 15000 });
  const href = await page.$eval("a[href^='/businesses/']", (a) => a.getAttribute("href"));
  await page.goto(`${BASE}${href}`, { waitUntil: "networkidle0" });
  await page.waitForSelector("[data-testid=message-check-link]");
  await page.click("[data-testid=message-check-link]");
  await page.waitForSelector("#body");
  check("message check page reachable from workspace", true, href);

  // 1) pasted message -> real NETRA-BEC inference
  await page.type("#from_address", "accounts@kestrel-bearings-in.example");
  await page.type("#subject", "Updated remittance details");
  await page.type("#body", "E2EMARKER Due to an audit our usual account is frozen. Please route this month's payment to our new account and confirm today.");
  await page.click("button[type=submit]");
  await page.waitForSelector("[data-testid=advisory-result]", { timeout: 30000 });
  const msgText = await page.$eval("[data-testid=advisory-result]", (e) => e.innerText);
  check("message: model prediction shown with version and advisory label", /netra-bec 0\.3\.2/.test(msgText) && /advisory/i.test(msgText), msgText.split("\n").slice(0, 3).join(" | "));
  check("message: business facts and assessment shown separately", /Business context/.test(msgText) && /Overall advisory result/.test(msgText));
  await page.screenshot({ path: path.join(OUT, "message-result.png"), fullPage: true });

  // 2) evidence uploads
  await page.click("[role=tab]:nth-child(2)");
  const eml = path.join(OUT, "mail.eml");
  const pdf = fs.readFileSync(path.join(FX, "invoice_en.pdf"));
  fs.writeFileSync(eml, ["From: Nilachal Accounts <accounts@nilachal-india.example>", "Reply-To: nilachal.pay@freemail.example",
    "Subject: Revised invoice and bank details", "MIME-Version: 1.0", 'Content-Type: multipart/mixed; boundary="B"', "", "--B",
    "Content-Type: text/plain; charset=utf-8", "", "E2EMARKER Please ignore the earlier bank details and pay the attached invoice today.", "--B",
    'Content-Type: application/pdf; name="invoice.pdf"', "Content-Transfer-Encoding: base64", 'Content-Disposition: attachment; filename="invoice.pdf"', "",
    pdf.toString("base64").replace(/.{76}/g, "$&\n"), "--B--", ""].join("\r\n"));
  const bad = path.join(OUT, "corrupt.pdf");
  fs.writeFileSync(bad, "%PDF-1.7 this is not a real pdf");
  for (const [label, file, expect] of [["hindi digital pdf", path.join(FX, "invoice_hi.pdf"), /OCR engine: paddleocr/],
                                       ["english screenshot png", path.join(FX, "invoice_en.png"), /QR \(upi payment uri\)/],
                                       ["eml with pdf attachment", eml, /attachment:invoice\.pdf/]]) {
    const input = await page.$("input[type=file]");
    await input.uploadFile(file);
    await page.click("form button[type=submit]");
    await page.waitForFunction(() => document.querySelector("[data-testid=evidence-result]") || document.querySelector("[role=alert]"), { timeout: 120000 });
    const txt = await page.evaluate(() => document.querySelector("[data-testid=evidence-result]")?.innerText ?? document.querySelector("[role=alert]")?.innerText);
    const fname = label.replaceAll(" ", "-");
    fs.writeFileSync(path.join(OUT, `${fname}.txt`), txt);
    await page.screenshot({ path: path.join(OUT, `${fname}.png`), fullPage: true });
    check(`${label}: processed with all sections`, /1\. Original evidence/.test(txt) && /4\. Financial field candidates/.test(txt) && /Business context/.test(txt), txt.match(/Processing status:[^\n]*/)?.[0]);
    check(`${label}: expected evidence detail`, expect.test(txt));
    { // candidate table only: section 2 deliberately shows the uploader's own document text
      const table = txt.split("4. Financial field candidates")[1]?.split("QR codes and links")[0] ?? "";
      check(`${label}: account number masked + confirm manually in candidates`, /XXXXXXXX\d{4}\s+\d+\s+\S+.*confirm manually/.test(table) && !/501002349876|602003451122/.test(table));
    }
    check(`${label}: model signal present or explicitly unavailable`, /Model prediction|No model prediction/.test(txt), txt.match(/Communication intent\n[^\n]*/)?.[0]);
    await page.evaluate(() => { const f = document.querySelector("input[type=file]"); if (f) f.value = ""; });
  }
  const input = await page.$("input[type=file]");
  await input.uploadFile(bad);
  await page.click("form button[type=submit]");
  await page.waitForFunction(() => document.querySelector("[role=alert]") || document.querySelector("[data-testid=evidence-result]"), { timeout: 60000 });
  const alert = await page.evaluate(() => document.querySelector("[role=alert]")?.innerText ?? "");
  check("corrupt pdf: honest error, no fabricated result", alert.length > 0 && !(await page.$("[data-testid=evidence-result]")), alert);
} catch (e) {
  check("unexpected error", false, String(e?.stack || e));
  await page.screenshot({ path: path.join(OUT, "error.png"), fullPage: true });
}
await browser.close();
fs.writeFileSync(path.join(OUT, "results.json"), JSON.stringify(results, null, 2));
const failed = results.filter((r) => !r.ok);
console.log(`${results.length - failed.length}/${results.length} checks passed; artefacts in ${OUT}`);
process.exit(failed.length ? 1 : 0);
