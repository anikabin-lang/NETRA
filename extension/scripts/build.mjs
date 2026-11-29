// Post-compile build step: copy static assets into dist/ and validate the manifest.
// Run via `npm run build` (after `tsc`). No bundler is needed for this skeleton.
import { cpSync, existsSync, readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const dist = join(root, "dist");

cpSync(join(root, "static"), dist, { recursive: true });

const manifest = JSON.parse(readFileSync(join(dist, "manifest.json"), "utf8"));
const problems = [];

if (manifest.manifest_version !== 3) problems.push("manifest_version must be 3");
const pkg = JSON.parse(readFileSync(join(root, "package.json"), "utf8"));
if (manifest.version !== pkg.version) problems.push(`manifest version ${manifest.version} != package.json ${pkg.version}`);

const referenced = [
  manifest.background?.service_worker,
  manifest.action?.default_popup,
  "popup.js",
  "popup.css",
  "content/selection.js",
].filter(Boolean);
for (const file of referenced) {
  if (!existsSync(join(dist, file))) problems.push(`missing build output: ${file}`);
}

// Keep the default permission surface minimal (docs/THREAT_MODEL_AND_SECURITY.md, T15).
const allowedPermissions = new Set(["storage", "activeTab", "scripting"]);
for (const p of manifest.permissions ?? []) {
  if (!allowedPermissions.has(p)) problems.push(`unexpected permission: ${p}`);
}
if (manifest.content_scripts) problems.push("static content_scripts are not allowed; inject on user action");
for (const h of manifest.host_permissions ?? []) {
  if (!/^http:\/\/(127\.0\.0\.1|localhost):8080\/\*$/.test(h)) problems.push(`unexpected host permission: ${h}`);
}

if (problems.length > 0) {
  console.error("Extension build failed:\n  - " + problems.join("\n  - "));
  process.exit(1);
}
console.log(`Extension built to ${dist} (manifest v${manifest.manifest_version}, version ${manifest.version})`);
