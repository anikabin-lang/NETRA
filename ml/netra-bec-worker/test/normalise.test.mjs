import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { normalise, phishingView, messageView } from "../normalise.mjs";

const fx = JSON.parse(readFileSync(new URL("./fixtures_normalise.json", import.meta.url), "utf8"));

test("normalise matches the Python implementation on every fixture", () => {
  for (const c of fx.normalise) assert.equal(normalise(c.in), c.out, JSON.stringify(c.in));
});
test("phishing and message views match Python", () => {
  const m = fx.views.message;
  assert.equal(phishingView(m.subject, m.body), fx.views.phishing_view);
  assert.equal(messageView(m), fx.views.message_view);
});
