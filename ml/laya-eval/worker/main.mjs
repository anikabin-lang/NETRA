// Entry point: loads the evaluated Laya bundle (pinned) and serves the shadow API.
//
//   LAYA_WORKER_TOKEN=<32+ chars> LAYA_CACHE=../.laya-cache node worker/main.mjs
//
// Env: LAYA_WORKER_HOST (default 127.0.0.1; only loopback or RFC 1918 private addresses),
//      LAYA_WORKER_PORT (8787), LAYA_WORKER_TIMEOUT_MS (15000), LAYA_WORKER_MAX_QUEUE (4),
//      LAYA_CACHE (existing weight cache; nothing is re-downloaded when present).
// The worker has no database access, no secrets other than its own bearer token,
// and never logs submitted evidence.
import { readFileSync } from "node:fs";
import { Laya } from "@receptron/laya";
import { buildSequence, renderOptions, toInternal } from "../node_modules/@receptron/laya/dist/sequence.js";
import { createWorker } from "./app.mjs";
import { QUESTION_SET } from "./question-set.mjs";

export const MODEL_REVISION = "d42786bdff8a7550316339c5fbf8f46caa83ea1b";
const host = process.env.LAYA_WORKER_HOST ?? "127.0.0.1";
const port = Number(process.env.LAYA_WORKER_PORT ?? 8787);
const log = (o) => console.log(JSON.stringify({ t: new Date().toISOString(), ...o }));

const PRIVATE = /^(127\.\d+\.\d+\.\d+|::1|localhost|10\.\d+\.\d+\.\d+|192\.168\.\d+\.\d+|172\.(1[6-9]|2\d|3[01])\.\d+\.\d+)$/;
if (!PRIVATE.test(host)) {
  console.error(`refusing to bind ${host}: only loopback or private addresses are allowed`);
  process.exit(2);
}

const laya = await Laya.load({ revision: MODEL_REVISION, cacheDir: process.env.LAYA_CACHE, sessionOptions: { intraOpNumThreads: 4 } });

// Self-check: no instruction or option may be silently cut by head_max_len / the 48-token option cap.
for (const [qid, qdef] of Object.entries(QUESTION_SET.questions)) {
  const q = toInternal(qdef);
  const opts = renderOptions(q).map((o) => laya.encode(" " + o).length);
  const head = laya.encode(`${q.t} question: ${q.ins}`).length;
  const optTotal = opts.reduce((s, n) => s + n + 1, 0);
  if (opts.some((n) => n > 48) || head > laya.config.head_max_len - optTotal || laya.config.head_max_len - optTotal < 16) {
    console.error(`question ${qid} would be truncated by the model's limits; refusing to start`);
    process.exit(3);
  }
  buildSequence(laya.encode, laya.ids, "", q, laya.config.max_len, laya.config.head_max_len);
}

const pkg = JSON.parse(readFileSync(new URL("../node_modules/@receptron/laya/package.json", import.meta.url)));
const model = { name: "laya", package: "@receptron/laya", package_version: pkg.version, onnx_repo: "receptron/laya-onnx", revision: MODEL_REVISION, max_len: laya.config.max_len };

const infer = async (state) => {
  const res = await laya.systemOne(state, QUESTION_SET.questions);
  const out = {};
  for (const [qid, a] of Object.entries(res.answers)) {
    out[qid] = a.type === "noul" || a.noul !== undefined
      ? { p_true: a.noul, noul: a.noul, answer_confidence: a.answer_confidence }
      : a.score !== undefined
        ? { score: a.score, probabilities: a.probabilities, answer_confidence: a.answer_confidence }
        : { choice: a.choice, probabilities: a.probabilities, answer_confidence: a.answer_confidence };
  }
  return { answers: out };
};

const server = createWorker({
  infer, token: process.env.LAYA_WORKER_TOKEN, questionSet: QUESTION_SET, model, log,
  timeoutMs: Number(process.env.LAYA_WORKER_TIMEOUT_MS ?? 15000), maxQueue: Number(process.env.LAYA_WORKER_MAX_QUEUE ?? 4),
});
server.listen(port, host, () => log({ event: "listening", host, port, question_set: QUESTION_SET.id, rss_mb: Math.round(process.memoryUsage().rss / 2 ** 20) }));
const stop = () => server.close(async () => { await laya.close(); process.exit(0); });
process.on("SIGINT", stop);
process.on("SIGTERM", stop);
