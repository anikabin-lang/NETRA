// Render the SYNTHETIC fixture HTML to a digital PDF (with text layer) and a screenshot PNG using the
// installed Chrome. Saves document.body.innerText as the OCR reference transcript.
//   NETRA_PUPPETEER_CORE=/path/to/puppeteer-core node fixtures/render.mjs fixtures/generated
import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
const require = createRequire(import.meta.url);
const puppeteer = require(process.env.NETRA_PUPPETEER_CORE || "puppeteer-core");
const dir = path.resolve(process.argv[2]);
const browser = await puppeteer.launch({ executablePath: process.env.CHROME_PATH || "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
const page = await browser.newPage();
await page.setViewport({ width: 900, height: 1200, deviceScaleFactor: 1.5 });
for (const f of fs.readdirSync(dir).filter((x) => x.endsWith(".html"))) {
  const base = path.join(dir, f.replace(/\.html$/, ""));
  await page.goto("file://" + path.join(dir, f), { waitUntil: "load" });
  await page.pdf({ path: base + ".pdf", format: "A4", printBackground: true });
  await page.screenshot({ path: base + ".png", fullPage: true });
  fs.writeFileSync(base + ".txt", await page.evaluate(() => document.body.innerText));
  console.log("rendered", f);
}
await browser.close();
