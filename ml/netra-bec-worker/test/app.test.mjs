import { test } from "node:test";
import assert from "node:assert/strict";
import { createWorker, validateRequest, shapeResponse, SCHEMA_VERSION } from "../app.mjs";
import { truncateIds } from "../model.mjs";

const TOKEN = "t".repeat(40);
const INTENTS = ["a", "b", "c"], INDS = ["x", "y"];
const manifest = { model_id: "netra-bec", version: "0.0.0-test", registry_status: "evaluated", preprocessing: "netra-text-1", backbone: "stub",
  labels: { intent: INTENTS, indicators: INDS }, thresholds: { phishing: 0.7, indicators: { x: 0.5, y: 0.3 } }, threshold_basis: { phishing: "test" } };
const stub = (scores) => ({ manifest, onnx_sha256: "0".repeat(64), score: async () => scores, explain: async () => ({ method: "sentence_occlusion", sentences: [] }) });
const good = { phishing: 0.9, intent: [0.2, 0.7, 0.1], indicators: [0.6, 0.1], tokens: { phishing_view: 5, message_view: 9 } };

async function start(model, opts = {}) {
  const logs = [];
  const srv = createWorker({ getModel: () => model, loadState: () => (model ? "ready" : "loading"), token: TOKEN, log: (o) => logs.push(o), ...opts });
  await new Promise((r) => srv.listen(0, "127.0.0.1", r));
  const url = `http://127.0.0.1:${srv.address().port}`;
  return { srv, url, logs };
}
const req = (body) => ({ schema_version: SCHEMA_VERSION, request_id: "r-1", message: { body: "Please pay today", subject: "Invoice" }, ...body });
const post = (url, body, token = TOKEN) => fetch(`${url}/v1/infer`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${token}` }, body: JSON.stringify(body) });

test("validation rejects unknown fields, bad ids, missing body and wrong schema", () => {
  assert.throws(() => validateRequest(req({ extra: 1 })), /not allowed/);
  assert.throws(() => validateRequest(req({ request_id: "bad id!" })), /request_id/);
  assert.throws(() => validateRequest(req({ message: { subject: "x" } })), /message.body/);
  assert.throws(() => validateRequest(req({ schema_version: "v0" })), /schema_version/);
  assert.throws(() => validateRequest(req({ message: { body: "x".repeat(20001) } })), /at most/);
});

test("response is typed, advisory and thresholded from the manifest", () => {
  const r = shapeResponse("r-1", good, stub(good), null, 12);
  assert.equal(r.authoritative, false);
  assert.equal(r.phishing.label, "phishing");
  assert.equal(r.phishing.calibrated_probability, false);
  assert.equal(r.intent.label, "b");
  assert.deepEqual(r.indicators.map((i) => i.present), [true, false]);
  assert.throws(() => shapeResponse("r", { ...good, intent: [0.5, 0.6, 0.1] }, stub(good), null, 1), /malformed/);
  assert.throws(() => shapeResponse("r", { ...good, phishing: 1.5 }, stub(good), null, 1), /malformed/);
});

test("HTTP: auth, model loading state, inference and no content in logs", async () => {
  const { srv, url, logs } = await start(stub(good));
  assert.equal((await post(url, req(), "wrong".repeat(10))).status, 401);
  const ok = await post(url, req({ message: { body: "SECRET-CONTENT pay now" } }));
  assert.equal(ok.status, 200);
  const j = await ok.json();
  assert.equal(j.schema_version, SCHEMA_VERSION);
  assert.equal(j.model.version, "0.0.0-test");
  assert.ok(!JSON.stringify(logs).includes("SECRET-CONTENT"));
  const h = await (await fetch(`${url}/healthz`)).json();
  assert.equal(h.status, "ready");
  srv.close();
  const s2 = await start(null);
  assert.equal((await post(s2.url, req())).status, 503);
  assert.equal((await (await fetch(`${s2.url}/healthz`)).json()).status, "loading");
  s2.srv.close();
});

test("timeouts and queue limits", async () => {
  const slow = { ...stub(good), score: () => new Promise((r) => setTimeout(() => r(good), 300)) };
  const { srv, url } = await start(slow, { timeoutMs: 50, maxQueue: 1 });
  const [a, b] = await Promise.all([post(url, req()), post(url, req())]);
  assert.deepEqual([a.status, b.status].sort(), [503, 504]);
  srv.close();
});

test("malformed model output becomes a 500 without details", async () => {
  const { srv, url } = await start(stub({ ...good, indicators: [2, 0] }));
  const r = await post(url, req());
  assert.equal(r.status, 500);
  assert.equal((await r.json()).error.code, "inference_failed");
  srv.close();
});

test("truncation keeps the closing special token", () => {
  assert.deepEqual(truncateIds([0, 5, 6, 7, 8, 2], 4), [0, 5, 6, 2]);
  assert.deepEqual(truncateIds([0, 5, 2], 4), [0, 5, 2]);
});
