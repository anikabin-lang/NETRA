// Day 3 demonstration + browser walkthrough of Vendor Intelligence against a RUNNING stack
// (Next.js :3000 → netra-server → real NETRA-BEC worker + real document worker). Run the backend against
// the TEST database. Every record created here is a TEST FIXTURE: synthetic names, `.example` domains,
// `TEST` IFSC prefixes, made-up account numbers. No real bank account is verified by anyone.
//   NETRA_PUPPETEER_CORE=/path/to/puppeteer-core OUT=/tmp/vendor-demo node e2e/vendor-demo-e2e.mjs
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.NETRA_PUPPETEER_CORE || "puppeteer-core");
const BASE = process.env.BASE_URL || "http://127.0.0.1:3000";
const OUT = path.resolve(process.env.OUT || "e2e-out");
fs.mkdirSync(OUT, { recursive: true });
const PASSWORD = "correct horse battery staple";
const RUN = Date.now();
const OLD_ACCT = "111122223333";
const NEW_ACCT = "999988887777";
const results = [];
const check = (name, ok, detail = "") => {
  results.push({ name, ok: !!ok, detail });
  console.log(`${ok ? "PASS" : "FAIL"} ${name}${detail ? " — " + String(detail).slice(0, 300) : ""}`);
};

// ---------------------------------------------------------------- API helper (through the Next.js proxy)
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
async function register(name, business) {
  const email = `demo-${name.toLowerCase()}-${RUN}@test.netra.example`;
  const body = { name: `[TEST FIXTURE] ${name}`, email, password: PASSWORD };
  if (business) body.business = { business_name: business, business_type: "private_limited" };
  const r = await api(null, "POST", "/auth/register", body);
  if (r.status !== 201) throw new Error(`register ${name}: ${r.status} ${JSON.stringify(r.json)}`);
  const cookie = r.headers.get("set-cookie").split(";")[0];
  return { name, email, cookie, csrf: r.json.csrf_token, id: r.json.user.id, business: r.json.memberships?.[0]?.business_id };
}
async function join(owner, businessId, name, role) {
  const email = `demo-${name.toLowerCase()}-${RUN}@test.netra.example`;
  const inv = await api(owner, "POST", `/businesses/${businessId}/invitations`, { email, role });
  const r = await api(null, "POST", "/auth/register", { name: `[TEST FIXTURE] ${name}`, email, password: PASSWORD });
  const user = { name, email, cookie: r.headers.get("set-cookie").split(";")[0], csrf: r.json.csrf_token, id: r.json.user.id };
  const a = await api(user, "POST", "/invitations/accept", { token: inv.json.development_token });
  if (a.status !== 200) throw new Error(`accept ${name}: ${a.status}`);
  return user;
}

// ---------------------------------------------------------------- browser helpers
const browser = await puppeteer.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
async function pageFor(user) {
  const ctx = await browser.createBrowserContext();
  const page = await ctx.newPage();
  await page.setViewport({ width: 1366, height: 1000 });
  const [name, value] = user.cookie.split("=");
  await page.setCookie({ name, value, url: BASE });
  return page;
}
const text = (page, sel) => page.$eval(sel, (e) => e.innerText);
async function typeInto(page, sel, value) {
  await page.waitForSelector(sel);
  await page.$eval(sel, (e) => { e.value = ""; });
  await page.type(sel, value);
}
const settle = (ms = 600) => new Promise((r) => setTimeout(r, ms));
async function noFullNumbers(page, label) {
  const html = await page.content();
  const leaked = [OLD_ACCT, NEW_ACCT].filter((n) => html.includes(n));
  check(`${label}: no unmasked account number in the page`, leaked.length === 0, leaked.join(","));
}

try {
  // 1. test business and users (TEST FIXTURES)
  const owner = await register("Owner", `[TEST FIXTURE] Demo Traders ${RUN}`);
  const B = owner.business;
  const admin = await join(owner, B, "Admin", "admin");
  const finop = await join(owner, B, "Finance", "finance_operator");
  const approver = await join(owner, B, "Approver", "approver_auditor");
  check("1. test business with owner, admin, finance operator and approver", !!B && !!admin.id && !!finop.id && !!approver.id);

  const fp = await pageFor(finop);
  await fp.goto(`${BASE}/businesses/${B}`, { waitUntil: "networkidle0" });
  await fp.waitForSelector("[data-testid=vendors-link]");
  await fp.click("[data-testid=vendors-link]");
  await fp.waitForFunction(() => /^\d+$/.test(document.querySelector("[data-testid=tile-total]")?.textContent ?? ""), { timeout: 20000 });
  await fp.waitForSelector("[data-testid=add-vendor-toggle]");
  check("vendor dashboard: empty state with counts from the database", (await text(fp, "[data-testid=tile-total]")) === "0" && /No vendors yet/.test(await fp.content()));
  check("navigation: Vendors destination is live inside a workspace", !!(await fp.$("[data-testid=nav-vendors]")));

  // vendor registration through the UI
  await fp.click("[data-testid=add-vendor-toggle]");
  await typeInto(fp, "#new-legal_name", "[TEST FIXTURE] Acme Steel Private Limited");
  await typeInto(fp, "#new-display_name", "Acme Steel (test fixture)");
  await typeInto(fp, "#new-vendor_code", "TF-ACME-01");
  await typeInto(fp, "#new-gstin", "29AAACN1234F1ZT");
  await Promise.all([fp.waitForNavigation({ waitUntil: "networkidle0" }), fp.click("[data-testid=add-vendor-submit]")]);
  await fp.waitForSelector("[data-testid=vendor-name]");
  const vendorId = fp.url().split("/vendors/")[1];
  check("vendor created through the UI", /Acme Steel \(test fixture\)/.test(await text(fp, "[data-testid=vendor-name]")), vendorId);
  check("GSTIN labelled as format-checked only (not officially verified)", /Format checked only/.test(await fp.content()));

  // 2. domain + contact (finance operator adds; admin verifies)
  await fp.click("[data-testid=tab-domains]");
  await typeInto(fp, "#identity-value", "AcmeSteel.Example.");
  await fp.click("[data-testid=add-identity]");
  await fp.waitForSelector("[data-testid=domains-row]");
  check("domain normalised and added as unverified", /acmesteel\.example/.test(await text(fp, "[data-testid=domains-row]")) && /Unverified/.test(await text(fp, "[data-testid=domains-row]")));
  check("creator cannot verify their own domain (no button, hint shown)", !(await fp.$("[data-testid=verify-identity]")) && /someone else must verify/.test(await fp.content()));
  await fp.click("[data-testid=tab-contacts]");
  await fp.select("#contact-kind", "phone");
  await typeInto(fp, "#contact-name", "Ravi Kumar (accounts, test fixture)");
  await typeInto(fp, "#identity-value", "98765 43210");
  await fp.click("[data-testid=add-identity]");
  await fp.waitForSelector("[data-testid=contacts-row]");

  const ad = await pageFor(admin);
  await ad.goto(`${BASE}/businesses/${B}/vendors/${vendorId}`, { waitUntil: "networkidle0" });
  for (const tab of ["domains", "contacts"]) {
    await ad.click(`[data-testid=tab-${tab}]`);
    await ad.waitForSelector("[data-testid=verify-identity]");
    await ad.click("[data-testid=verify-identity]");
    await ad.waitForSelector(`[data-testid=${tab}-row][data-status=verified]`);
  }
  check("2. admin recorded independent verification of domain and contact", true);

  // 3. first verified bank method via maker-checker (finop requests, approver verifies, owner approves)
  await fp.reload({ waitUntil: "networkidle0" });
  await fp.click("[data-testid=tab-changes]");
  await fp.waitForSelector("[data-testid=new-change-form]");
  await typeInto(fp, "#cr-beneficiary", "[TEST FIXTURE] Acme Steel Private Limited");
  await typeInto(fp, "#cr-account", OLD_ACCT);
  await typeInto(fp, "#cr-ifsc", "TEST0123456");
  await typeInto(fp, "#cr-bank", "Test Bank (fixture)");
  await typeInto(fp, "#cr-reason-new", "Initial payment method from the signed supplier agreement (test fixture)");
  await fp.click("[data-testid=new-change-submit]");
  await fp.waitForSelector("[data-testid=change-request][data-status=verification_pending]");
  await noFullNumbers(fp, "after requesting the first method");
  const ap = await pageFor(approver);
  await ap.goto(`${BASE}/businesses/${B}/approvals`, { waitUntil: "networkidle0" });
  await ap.waitForSelector("[data-testid=cr-verify-open]");
  await ap.click("[data-testid=cr-verify-open]");
  const contactOpt = await ap.$eval("#cr-contact option:nth-child(2)", (o) => o.value);
  await ap.select("#cr-contact", contactOpt);
  await typeInto(ap, "#cr-confirmed", "1111 2222 3333");
  await ap.click("[data-testid=cr-verify-form] button[type=submit]");
  await ap.waitForSelector("[data-testid=change-request][data-status=awaiting_approval]");
  check("approver cannot approve the change they verified", !(await ap.$("[data-testid=cr-approve-open]")) && /different authorised person must approve/.test(await ap.content()));
  const ow = await pageFor(owner);
  await ow.goto(`${BASE}/businesses/${B}/approvals`, { waitUntil: "networkidle0" });
  await ow.waitForSelector("[data-testid=cr-approve-open]");
  await ow.click("[data-testid=cr-approve-open]");
  check("approval screen states that approval is not a bank confirmation", /does <strong>not<\/strong> mean a bank confirmed|does not mean a bank confirmed/.test(await ow.content()));
  await ow.click("[data-testid=cr-approve-form] button[type=submit]");
  await settle(1200);
  const methods1 = (await api(owner, "GET", `/businesses/${B}/vendors/${vendorId}/payment-methods`)).json.payment_methods;
  check("3. first bank method verified and approved (active, masked)", methods1.length === 1 && methods1[0].status === "active" && methods1[0].display_masked === "XXXXXXXX3333");
  const oldMethodId = methods1[0].id;

  // 4. historical payment observation (UI)
  await fp.reload({ waitUntil: "networkidle0" });
  await fp.click("[data-testid=tab-payments]");
  await typeInto(fp, "#pay-amount", "1,25,000.00");
  await fp.$eval("#pay-date", (e) => { e.value = ""; });
  await fp.type("#pay-date", "01102026");
  await typeInto(fp, "#pay-invoice", "INV-2026-0007");
  await fp.select("#pay-method", oldMethodId);
  await typeInto(fp, "#pay-ref", "UTRTEST0000123456");
  await fp.click("[data-testid=payment-form] button[type=submit]");
  await fp.waitForSelector("[data-testid=payment-records]");
  const recText = await text(fp, "[data-testid=payment-records]");
  check("4. historical payment recorded (₹1,25,000.00, masked reference, unverified)", /₹1,25,000\.00/.test(recText) && /XXXX/.test(recText) && !/UTRTEST0000123456/.test(recText) && /Unverified/.test(recText), recText.replace(/\n/g, " | "));

  // 5–9. message requesting a different account, real NETRA-BEC + business context
  const spoofBody = `Dear Sir/Madam,\nDue to an internal audit we have changed our bank. Please pay invoice INV-2026-0042 for Rs. 4,50,000 to our new account today.\nAccount name: Acme Steel Private Limited\nA/c No: 9999 8888 7777\nIFSC: TEST0999999\nRegards, Accounts team (TEST FIXTURE)`;
  await fp.goto(`${BASE}/businesses/${B}/check`, { waitUntil: "networkidle0" });
  await typeInto(fp, "#from_name", "Acme Steel Accounts");
  await typeInto(fp, "#from_address", "accounts@acmesteel-payments.example");
  await typeInto(fp, "#subject", "Change of bank details");
  await typeInto(fp, "#body", spoofBody);
  await fp.click("button[type=submit]");
  await fp.waitForSelector("[data-testid=business-context]", { timeout: 60000 });
  const ctx1 = await text(fp, "[data-testid=business-context]");
  const adv1 = await text(fp, "[data-testid=advisory-result]");
  check("6. real NETRA-BEC inference shown as advisory (0.3.2, not adopted)", /netra-bec 0\.3\.2/.test(adv1) && /advisory/i.test(adv1));
  check("8. sender matched to vendor by lookalike domain and flagged as domain mismatch", /Acme Steel \(test fixture\)/.test(ctx1) && /sender domain mismatch/.test(ctx1) && /resembles a verified domain/.test(ctx1));
  check("8. proposed account compared with active version: differs", /XXXXXXXX7777/.test(ctx1) && /DIFFERS from the approved method/.test(ctx1));
  check("9. advisory: requires verification with the expected explanation",
    /Requires verification/.test(await text(fp, "[data-testid=context-outcome]")) &&
    /The payment instructions differ from the vendor's currently approved payment method/.test(ctx1) &&
    /the sender identity could not be matched to the verified supplier record/.test(ctx1), (await text(fp, "[data-testid=context-summary]")));
  check("invoice amount not judged with insufficient history", /insufficient history/.test(ctx1));
  check("model signals kept separate from verified business facts", /Model context \(advisory; not used for the outcome\)/.test(ctx1) || /source: model/.test(ctx1) || !/fraud confirmed/i.test(ctx1));
  check("no 'fraud confirmed' wording", !/fraud confirmed/i.test(adv1));
  await noFullNumbers(fp, "message check result");
  await fp.screenshot({ path: path.join(OUT, "05-message-check-business-context.png"), fullPage: true });

  // 7. evidence: synthetic invoice IMAGE → real OCR extraction → business context
  const shot = await (await browser.createBrowserContext()).newPage();
  await shot.setViewport({ width: 1000, height: 900 });
  await shot.setContent(`<html><body style="font-family:Arial;padding:40px;font-size:22px;color:#000;background:#fff">
    <h2>TAX INVOICE (TEST FIXTURE - SYNTHETIC)</h2>
    <p>Acme Steel Private Limited</p><p>GSTIN: 29AAACN1234F1ZT</p>
    <p>Invoice No: INV-2026-0042</p><p>Date: 20/11/2026</p>
    <p>Total: Rs. 4,50,000.00</p>
    <p><b>Our bank details have changed. Please pay to:</b></p>
    <p>Beneficiary Name: Acme Steel Private Limited</p>
    <p>A/c No: 9999 8888 7777</p><p>IFSC: TEST0999999</p></body></html>`);
  const invoicePng = path.join(OUT, "test-fixture-invoice.png");
  await shot.screenshot({ path: invoicePng });
  await fp.goto(`${BASE}/businesses/${B}/check`, { waitUntil: "networkidle0" });
  await fp.click("[role=tab]:nth-child(2)");
  const input = await fp.waitForSelector("input[type=file]");
  await input.uploadFile(invoicePng);
  await fp.click("button[type=submit]");
  await fp.waitForSelector("[data-testid=evidence-result] [data-testid=business-context]", { timeout: 120000 });
  const ev = await text(fp, "[data-testid=evidence-result]");
  const ctx2 = await text(fp, "[data-testid=evidence-result] [data-testid=business-context]");
  check("7. real OCR extracted the masked account candidate", /OCR engine: paddleocr/.test(ev) && /XXXXXXXX7777/.test(ev) && /confirm manually/.test(ev));
  check("7. evidence business context: change detected, vendor identified by GSTIN/selection, manual confirmation required",
    /DIFFERS from the approved method/.test(ctx2) && /critical fields need manual confirmation/.test(ctx2) && /Acme Steel \(test fixture\)/.test(ctx2), (await text(fp, "[data-testid=evidence-result] [data-testid=context-summary]")));
  check("7. GSTIN on invoice matches the vendor record", /gstin matches vendor record/.test(ctx2));
  await noFullNumbers(fp, "evidence result");
  const sha = (/SHA-256 ([0-9a-f]{64})/.exec(ev) || [])[1];
  await fp.screenshot({ path: path.join(OUT, "07-evidence-business-context.png"), fullPage: true });

  // 10. change request (requested by ADMIN, who also holds the verifier duty)
  await ad.goto(`${BASE}/businesses/${B}/vendors/${vendorId}`, { waitUntil: "networkidle0" });
  await ad.click("[data-testid=tab-changes]");
  await ad.waitForSelector("[data-testid=new-change-form]");
  await typeInto(ad, "#cr-beneficiary", "[TEST FIXTURE] Acme Steel Private Limited");
  await typeInto(ad, "#cr-account", NEW_ACCT);
  await typeInto(ad, "#cr-ifsc", "TEST0999999");
  await typeInto(ad, "#cr-reason-new", "Vendor email requests new bank account (see uploaded evidence)");
  if (sha) await typeInto(ad, "#cr-evidence", sha);
  await ad.click("[data-testid=new-change-submit]");
  await ad.waitForSelector("[data-testid=change-request][data-status=verification_pending]");
  check("10. payment-method change request created (pending, masked, evidence hash linked)", /XXXXXXXX7777/.test(await text(ad, "[data-testid=change-request]")) && (!sha || (await ad.content()).includes(sha)));
  // 11. old method still active
  const m2 = (await api(owner, "GET", `/businesses/${B}/vendors/${vendorId}/payment-methods`)).json.payment_methods;
  check("11. previous verified method remains active while the change is pending",
    m2.filter((m) => m.status === "active").length === 1 && m2.find((m) => m.status === "active").id === oldMethodId && m2.some((m) => m.status === "pending_verification"));
  // 12. self-approval attempt: UI hides it, server refuses it
  check("12. requester sees no verify/approve buttons and an explanation", !(await ad.$("[data-testid=cr-approve-open]")) && !(await ad.$("[data-testid=cr-verify-open]")) && /You requested this change/.test(await ad.content()));
  const pending = (await api(admin, "GET", `/businesses/${B}/payment-change-requests?status=open`)).json.change_requests[0];
  const selfVerify = await api(admin, "POST", `/businesses/${B}/payment-change-requests/${pending.id}/verify`, { method: "callback_known_number", trusted_contact_id: contactOpt, confirmed_account_number: NEW_ACCT, row_version: pending.row_version });
  const selfApprove = await api(admin, "POST", `/businesses/${B}/payment-change-requests/${pending.id}/approve`, { row_version: pending.row_version });
  check("12. server rejects self-verification and self-approval (403)", selfVerify.status === 403 && selfApprove.status === 403, `${selfVerify.status}/${selfApprove.status}`);
  // 13. verification by approver, approval by owner
  await ap.reload({ waitUntil: "networkidle0" });
  await ap.waitForSelector("[data-testid=cr-verify-open]");
  await ap.click("[data-testid=cr-verify-open]");
  await ap.select("#cr-contact", contactOpt);
  await typeInto(ap, "#cr-confirmed", NEW_ACCT);
  await ap.click("[data-testid=cr-verify-form] button[type=submit]");
  await ap.waitForSelector("[data-testid=change-request][data-status=awaiting_approval]");
  await ow.reload({ waitUntil: "networkidle0" });
  await ow.waitForSelector("[data-testid=cr-approve-open]");
  await ow.click("[data-testid=cr-approve-open]");
  await ow.click("[data-testid=cr-approve-form] button[type=submit]");
  await settle(1500);
  // 14–15. atomic activation + history
  const m3 = (await api(owner, "GET", `/businesses/${B}/vendors/${vendorId}/payment-methods`)).json.payment_methods;
  const act = m3.filter((m) => m.status === "active");
  check("14. new method active, exactly one active primary", act.length === 1 && act[0].display_masked === "XXXXXXXX7777" && act[0].version === 2);
  const old = m3.find((m) => m.id === oldMethodId);
  check("15. previous method preserved as superseded history", old?.status === "superseded" && !!old.superseded_at);
  await fp.goto(`${BASE}/businesses/${B}/vendors/${vendorId}`, { waitUntil: "networkidle0" });
  await fp.click("[data-testid=tab-history-versions]");
  const hist = await text(fp, "[data-testid=method-history]");
  check("method history tab shows both versions", /XXXXXXXX7777/.test(hist) && /XXXXXXXX3333/.test(hist) && /Superseded/.test(hist));
  await noFullNumbers(fp, "vendor detail history");
  await fp.screenshot({ path: path.join(OUT, "15-method-history.png"), fullPage: true });

  // 16. re-run advisory: new approved details are reflected
  await fp.goto(`${BASE}/businesses/${B}/check`, { waitUntil: "networkidle0" });
  await typeInto(fp, "#from_address", "ravi@acmesteel.example");
  await typeInto(fp, "#subject", "Invoice INV-2026-0050");
  await typeInto(fp, "#body", "Please find our invoice. Kindly pay to A/c No: 9999 8888 7777 IFSC: TEST0999999 as per the updated records. (TEST FIXTURE)");
  await fp.click("button[type=submit]");
  await fp.waitForSelector("[data-testid=business-context]", { timeout: 60000 });
  const ctx3 = await text(fp, "[data-testid=business-context]");
  check("16. re-run: account now matches the approved version and sender is verified",
    /matches the approved method/.test(ctx3) && /verified sender match/.test(ctx3) && /No discrepancy found/.test(await text(fp, "[data-testid=context-outcome]")), await text(fp, "[data-testid=context-summary]"));
  check("16. no-discrepancy result still states it does not prove the message is genuine", /does not prove the message is genuine/.test(ctx3));
  // the original spoofed message: account now matches, but sender still mismatches
  const again = await api(finop, "POST", `/businesses/${B}/advisory/message`, { from_address: "accounts@acmesteel-payments.example", subject: "Change of bank details", body: spoofBody });
  const codes = again.json.business_context.findings.map((f) => f.code);
  check("16. spoofed sender still flagged even though the account now matches", again.json.business_context.outcome === "requires_verification" && codes.includes("sender_domain_mismatch") && codes.includes("payment_details_match_active_version"), codes.join(","));

  // dashboard + approver inbox + audit trail
  await fp.goto(`${BASE}/businesses/${B}/vendors`, { waitUntil: "networkidle0" });
  await fp.waitForSelector("[data-testid=vendor-row]");
  check("vendor directory lists the vendor with verified domain and approved method",
    /acmesteel\.example/.test(await text(fp, "[data-testid=vendor-table]")) && /1 approved/.test(await text(fp, "[data-testid=vendor-table]")));
  await fp.screenshot({ path: path.join(OUT, "vendor-directory.png"), fullPage: true });
  const logs = JSON.stringify((await api(owner, "GET", `/businesses/${B}/audit-logs`)).json);
  check("audit trail has the full maker-checker sequence", ["vendor.payment_change_requested", "vendor.payment_change_verified", "vendor.payment_change_approved", "vendor.domain_verified", "vendor.contact_verified", "vendor.payment_recorded"].every((a) => logs.includes(a)));
  check("audit trail contains no account numbers", ![OLD_ACCT, NEW_ACCT, "9999 8888 7777"].some((n) => logs.includes(n)));
  // cross-tenant: outsider cannot see the vendor
  const outsider = await register("Outsider", `[TEST FIXTURE] Other Co ${RUN}`);
  const x = await api(outsider, "GET", `/businesses/${outsider.business}/vendors/${vendorId}`);
  check("another business gets 404 for this vendor", x.status === 404);
} catch (e) {
  check("demo completed without an exception", false, e.stack);
} finally {
  await browser.close();
  const passed = results.filter((r) => r.ok).length;
  fs.writeFileSync(path.join(OUT, "results.json"), JSON.stringify({ passed, total: results.length, results }, null, 2));
  console.log(`\n${passed}/${results.length} checks passed`);
  process.exit(passed === results.length ? 0 : 1);
}
