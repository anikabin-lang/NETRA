// Zero-shot evaluation of @receptron/laya on NETRA's synthetic held-out splits.
//
// Usage:
//   LAYA_CACHE=../.laya-cache node evaluate.mjs --split test --out results/test.jsonl
//
// Per record: one systemOne() call with four typed questions. Writes every raw
// answer (probabilities, scores, noul values, answer_confidence), input token
// count, a truncation flag, and latency. Metrics are computed separately by
// score.py against NETRA's labels. Nothing here is used by the NETRA app.
import { readFileSync, writeFileSync, mkdirSync, createReadStream } from "node:fs";
import { dirname } from "node:path";
import { createInterface } from "node:readline";
import { performance } from "node:perf_hooks";
import { Laya } from "@receptron/laya";

const args = Object.fromEntries(
  process.argv.slice(2).reduce((acc, v, i, a) => (v.startsWith("--") ? [...acc, [v.slice(2), a[i + 1]]] : acc), []),
);
const SPLIT = args.split ?? "test";
const DATA = args.data ?? "../data/netra-fraud-v0.1";
const OUT = args.out ?? `results/${SPLIT}.jsonl`;
// Pinned Hugging Face revision of receptron/laya-onnx (verified 2026-11-28).
const REVISION = args.revision ?? "d42786bdff8a7550316339c5fbf8f46caa83ea1b";
const LIMIT = args.limit ? Number(args.limit) : Infinity;

import { QUESTIONS } from "./questions.mjs";
export { QUESTIONS };

async function readJsonl(path) {
  const rows = [];
  const rl = createInterface({ input: createReadStream(path), crlfDelay: Infinity });
  for await (const line of rl) if (line.trim()) rows.push(JSON.parse(line));
  return rows;
}

const rssMb = () => Math.round(process.memoryUsage().rss / 2 ** 20);

const t0 = performance.now();
const rssBefore = rssMb();
// --modelDir uses a locally exported bundle (e.g. the multilingual checkpoint) instead of downloading.
const MODEL_DIR = args.modelDir;
const laya = await Laya.load({ revision: REVISION, cacheDir: process.env.LAYA_CACHE, modelDir: MODEL_DIR, sessionOptions: { intraOpNumThreads: 4 } });
const loadMs = Math.round(performance.now() - t0);
const maxLen = laya.config.max_len;
console.error(JSON.stringify({ event: "loaded", load_ms: loadMs, rss_mb: rssMb(), rss_before_mb: rssBefore, max_len: maxLen, head_max_len: laya.config.head_max_len, node: process.version }));

const rows = (await readJsonl(`${DATA}/${SPLIT}.jsonl`)).slice(0, LIMIT);
mkdirSync(dirname(OUT), { recursive: true });
const lines = [];
let peakRss = rssMb();
const latencies = [];
for (const [i, rec] of rows.entries()) {
  const start = performance.now();
  const res = await laya.systemOne(rec.text, QUESTIONS);
  const ms = performance.now() - start;
  latencies.push(ms);
  peakRss = Math.max(peakRss, rssMb());
  const a = res.answers;
  lines.push(JSON.stringify({
    id: rec.id, label: rec.label, language: rec.language, channel: rec.channel, scenario_id: rec.scenario_id,
    // usage.input_tokens is the SUM over all question sequences, not the evidence length.
    // Real per-question truncation is measured by truncation_check.mjs.
    input_tokens_all_questions: res.usage.input_tokens,
    latency_ms: Math.round(ms * 10) / 10,
    scam_type: { choice: a.scam_type.choice, probabilities: a.scam_type.probabilities, answer_confidence: a.scam_type.answer_confidence },
    suspiciousness: { score: a.suspiciousness.score, probabilities: a.suspiciousness.probabilities, answer_confidence: a.suspiciousness.answer_confidence },
    needs_verification: { noul: a.needs_verification.noul, answer_confidence: a.needs_verification.answer_confidence },
    ambiguous: { noul: a.ambiguous.noul, answer_confidence: a.ambiguous.answer_confidence },
  }));
  if ((i + 1) % 50 === 0) console.error(JSON.stringify({ event: "progress", done: i + 1, of: rows.length, rss_mb: rssMb() }));
}
writeFileSync(OUT, lines.join("\n") + "\n");
latencies.sort((x, y) => x - y);
const pct = (p) => Math.round(latencies[Math.min(latencies.length - 1, Math.floor(latencies.length * p))] * 10) / 10;
const meta = {
  package: "@receptron/laya", package_version: JSON.parse(readFileSync("node_modules/@receptron/laya/package.json")).version,
  onnxruntime_node: JSON.parse(readFileSync("node_modules/onnxruntime-node/package.json")).version,
  model_repo: MODEL_DIR ? `local export of convaiinnovations/laya (${MODEL_DIR}; see laya-eval/README.md)` : "receptron/laya-onnx", model_revision: MODEL_DIR ? "convaiinnovations/laya@246177e5cb70334c9831c0730864a93c836aac8f multilingual/" : REVISION, max_len: maxLen, head_max_len: laya.config.head_max_len,
  node: process.version, platform: `${process.platform}/${process.arch}`, split: SPLIT, data: DATA, n: rows.length,
  load_ms: loadMs, peak_rss_mb: peakRss, latency_ms: { p50: pct(0.5), p95: pct(0.95), max: pct(1) },
  questions_per_call: Object.keys(QUESTIONS).length, intra_op_threads: 4,
};
writeFileSync(OUT.replace(/\.jsonl$/, ".meta.json"), JSON.stringify(meta, null, 2) + "\n");
console.error(JSON.stringify({ event: "done", ...meta }));
await laya.close();
