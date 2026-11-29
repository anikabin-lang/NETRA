// Measure what Laya actually sees per question: evidence tokens kept vs total,
// whether instructions or options were cut. Uses the package's own buildSequence
// and tokenizer, so it reflects exactly what systemOne() feeds the model.
//
// Usage: LAYA_CACHE=../.laya-cache node truncation_check.mjs --split test --out results/test.truncation.json
import { readFileSync, writeFileSync } from "node:fs";
import { Laya } from "@receptron/laya";
import { buildSequence, renderOptions, toInternal, serializeState } from "./node_modules/@receptron/laya/dist/sequence.js";
import { QUESTIONS } from "./questions.mjs";

const args = Object.fromEntries(process.argv.slice(2).reduce((a, v, i, all) => (v.startsWith("--") ? [...a, [v.slice(2), all[i + 1]]] : a), []));
const split = args.split ?? "test";
const data = args.data ?? "../data/netra-fraud-v0.1";
const laya = await Laya.load({ revision: args.revision ?? "d42786bdff8a7550316339c5fbf8f46caa83ea1b", cacheDir: process.env.LAYA_CACHE, modelDir: args.modelDir });
const { max_len: maxLen, head_max_len: headMaxLen } = laya.config;
const rows = readFileSync(`${data}/${split}.jsonl`, "utf8").split("\n").filter(Boolean).map((l) => JSON.parse(l));

const perQuestion = {};
const records = [];
for (const rec of rows) {
  const recInfo = { id: rec.id, language: rec.language, state_tokens: laya.encode(serializeState(rec.text)).length, questions: {} };
  for (const [qid, qdef] of Object.entries(QUESTIONS)) {
    const q = toInternal(qdef);
    const headFull = laya.encode(`${q.t} question: ${q.ins}`).length;
    const optFull = renderOptions(q).map((o) => laya.encode(" " + o).length);
    const { ids } = buildSequence(laya.encode, laya.ids, rec.text, q, maxLen, headMaxLen);
    // header = cls + head + sep + options(with mask tokens) + sep; then state; then sep
    const optKept = optFull.map((n) => Math.min(n, 48));
    const optTotal = optKept.reduce((s, n) => s + n + 1, 0);
    const headKept = Math.max(8, headMaxLen - optTotal);
    const headerLen = 1 + Math.min(headFull, headKept) + 1 + optTotal + 1;
    const room = Math.max(0, maxLen - headerLen - 1);
    const kept = Math.min(recInfo.state_tokens, room);
    const info = {
      room, kept, cut_tokens: recInfo.state_tokens - kept,
      instruction_cut: headFull > headKept, option_cut: optFull.some((n) => n > 48), seq_len: ids.length,
    };
    recInfo.questions[qid] = info;
    const agg = (perQuestion[qid] ??= { records: 0, evidence_truncated: 0, max_cut_tokens: 0, instruction_cut: false, option_cut: false, room: info.room });
    agg.records += 1;
    agg.evidence_truncated += info.cut_tokens > 0 ? 1 : 0;
    agg.max_cut_tokens = Math.max(agg.max_cut_tokens, info.cut_tokens);
    agg.instruction_cut ||= info.instruction_cut;
    agg.option_cut ||= info.option_cut;
  }
  records.push(recInfo);
}
const stateTokens = records.map((r) => r.state_tokens).sort((a, b) => a - b);
const summary = {
  split, n: rows.length, max_len: maxLen, head_max_len: headMaxLen,
  state_tokens: { median: stateTokens[Math.floor(stateTokens.length / 2)], max: stateTokens.at(-1) },
  per_question: perQuestion,
  records_with_any_evidence_truncation: records.filter((r) => Object.values(r.questions).some((q) => q.cut_tokens > 0)).length,
};
writeFileSync(args.out ?? `results/${split}.truncation.json`, JSON.stringify({ summary, records }, null, 1) + "\n");
console.log(JSON.stringify(summary, null, 2));
await laya.close();
