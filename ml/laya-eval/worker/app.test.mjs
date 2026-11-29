// node --test worker/  (uses a stub model; no weights are loaded)
import { test } from "node:test";
import assert from "node:assert/strict";
import { createWorker, SCHEMA_VERSION, validateRequest, RequestError } from "./app.mjs";
import { QUESTION_SET } from "./question-set.mjs";

const TOKEN = "t".repeat(40);
const SECRET_TEXT = "Pay Rs 4,18,500 to A/c 1234567890123 IFSC TEST0000999 today";
const stubAnswers = () => {
  const a = {};
  for (const [qid, q] of Object.entries(QUESTION_SET.questions)) {
    if (q.type === "noul") a[qid] = { p_true: 0.3, noul: 0.3, answer_confidence: 0.7 };
    else {
      const keys = q.type === "choice" ? Object.keys(q.criteria) : q.criteria.map((_, i) => String(i));
      const probabilities = Object.fromEntries(keys.map((k) => [k, 1 / keys.length]));
      a[qid] = q.type === "choice" ? { choice: keys[0], probabilities, answer_confidence: 1 / keys.length } : { score: 1.5, probabilities, answer_confidence: 0.25 };
    }
  }
  return a;
};

async function start(opts = {}) {
  const logs = [];
  const server = createWorker({
    infer: opts.infer ?? (async () => ({ answers: stubAnswers() })),
    token: TOKEN, questionSet: QUESTION_SET, model: { name: "stub" }, timeoutMs: opts.timeoutMs ?? 2000,
    maxQueue: opts.maxQueue ?? 4, log: (o) => logs.push(JSON.stringify(o)),
  });
  await new Promise((r) => server.listen(0, "127.0.0.1", r));
  const url = `http://127.0.0.1:${server.address().port}`;
  return { server, url, logs };
}

const body = (over = {}) => JSON.stringify({ request_id: "req-1", evidence: { message: { from_address: "a@b.example", subject: "x", body: SECRET_TEXT } }, ...over });
const post = (url, b, headers = {}) => fetch(`${url}/v1/shadow/infer`, { method: "POST", body: b, headers: { "content-type": "application/json", authorization: `Bearer ${TOKEN}`, ...headers } });

test("valid request returns versioned shadow response and logs no evidence", async () => {
  const { server, url, logs } = await start();
  const res = await post(url, body());
  assert.equal(res.status, 200);
  const j = await res.json();
  assert.equal(j.schema_version, SCHEMA_VERSION);
  assert.equal(j.mode, "shadow");
  assert.match(j.notice, /Not a validated fraud probability/);
  assert.equal(j.question_set, "netra-shadow-v1");
  assert.ok(j.answers.intent.choice);
  assert.ok(!logs.join("\n").includes("1234567890123") && !logs.join("\n").includes("Rs 4,18,500"));
  server.close();
});

test("auth is required and checked", async () => {
  const { server, url } = await start();
  assert.equal((await post(url, body(), { authorization: "" })).status, 401);
  assert.equal((await post(url, body(), { authorization: "Bearer wrong" })).status, 401);
  server.close();
});

test("schema validation rejects unknown fields, bad types and oversize bodies", async () => {
  const { server, url } = await start();
  assert.equal((await post(url, body({ questions: { x: {} } }))).status, 422); // clients cannot inject questions
  assert.equal((await post(url, JSON.stringify({ request_id: "bad id!", evidence: { message: { body: "x" } } }))).status, 422);
  assert.equal((await post(url, JSON.stringify({ request_id: "r", evidence: { message: { body: "" } } }))).status, 422);
  assert.equal((await post(url, JSON.stringify({ request_id: "r", evidence: { message: { body: "x" }, extracted: { amount_minor: 1.5 } } }))).status, 422);
  assert.equal((await post(url, "{not json")).status, 400);
  assert.equal((await post(url, body(), { "content-type": "text/plain" })).status, 415);
  const big = JSON.stringify({ request_id: "r", evidence: { message: { body: "x".repeat(40000) } } });
  assert.equal((await post(url, big)).status, 413);
  server.close();
});

test("validateRequest accepts structured extracted fields", () => {
  const v = validateRequest({ request_id: "r1", evidence: { message: { body: "hi" }, extracted: { sender_domain: "x.example", mentions_new_beneficiary: true, amount_minor: 4185000, currency: "INR" } } });
  assert.equal(v.state.extracted.amount_minor, 4185000);
  assert.throws(() => validateRequest({ request_id: "r1", evidence: { message: { body: "hi" }, extracted: { approve: true } } }), RequestError);
});

test("timeout returns 504 and a full queue returns 503", async () => {
  const slow = await start({ infer: () => new Promise((r) => setTimeout(() => r({ answers: stubAnswers() }), 500)), timeoutMs: 100, maxQueue: 1 });
  const first = post(slow.url, body());
  const second = await post(slow.url, body());
  assert.equal(second.status, 503);
  assert.equal((await first).status, 504);
  await new Promise((r) => setTimeout(r, 600));
  slow.server.close();
});

test("malformed model output is not passed through", async () => {
  const bad = await start({ infer: async () => ({ answers: { intent: { choice: "x", probabilities: { a: 2 } } } }) });
  const res = await post(bad.url, body());
  assert.equal(res.status, 500);
  assert.ok(!(await res.text()).includes("probabilities"));
  bad.server.close();
});
