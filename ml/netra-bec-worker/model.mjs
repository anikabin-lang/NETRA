// ONNX model loading and inference for NETRA-BEC (no HTTP code here).
import { createHash } from "node:crypto";
import { createReadStream, readFileSync } from "node:fs";
import { join } from "node:path";
import * as ort from "onnxruntime-node";
import { Tokenizer } from "@huggingface/tokenizers";
import { messageView, phishingView, PREPROCESSING_VERSION } from "./normalise.mjs";

const softmax = (a) => { const m = Math.max(...a); const e = a.map((x) => Math.exp(x - m)); const s = e.reduce((p, q) => p + q, 0); return e.map((x) => x / s); };
const sigmoid = (x) => 1 / (1 + Math.exp(-x));

export async function sha256File(path) {
  const h = createHash("sha256");
  for await (const chunk of createReadStream(path)) h.update(chunk);
  return h.digest("hex");
}

export function truncateIds(ids, maxLen) {
  // Same as HF truncation=True for single sequences: keep the first tokens and the closing special token.
  return ids.length <= maxLen ? ids : [...ids.slice(0, maxLen - 1), ids[ids.length - 1]];
}

/**
 * Load the exported model directory; verifies the ONNX checksum against manifest.json.
 * `expectedSha256` pins the deployment (deploy/cloudrun/models.manifest.json): a model directory fetched from
 * storage whose manifest names a different checksum is refused before anything is loaded.
 */
export async function loadModel(dir, { threads = 4, expectedSha256 = null } = {}) {
  const manifest = JSON.parse(readFileSync(join(dir, "manifest.json"), "utf8"));
  if (manifest.preprocessing !== PREPROCESSING_VERSION) throw new Error(`preprocessing mismatch: model ${manifest.preprocessing}, worker ${PREPROCESSING_VERSION}`);
  if (expectedSha256 && manifest.onnx_sha256 !== expectedSha256) throw new Error("model is not the pinned deployment version; refusing to load");
  const onnxPath = join(dir, manifest.onnx_file);
  const digest = await sha256File(onnxPath);
  if (digest !== manifest.onnx_sha256) throw new Error("model checksum mismatch; refusing to load");
  const tok = new Tokenizer(JSON.parse(readFileSync(join(dir, "tokenizer.json"), "utf8")), JSON.parse(readFileSync(join(dir, "tokenizer_config.json"), "utf8")));
  const session = await ort.InferenceSession.create(onnxPath, { intraOpNumThreads: threads, graphOptimizationLevel: "all" });

  async function run(text, maxLen) {
    const ids = truncateIds(tok.encode(text).ids, maxLen);
    const t = (arr) => new ort.Tensor("int64", BigInt64Array.from(arr.map(BigInt)), [1, arr.length]);
    const out = await session.run({ input_ids: t(ids), attention_mask: t(ids.map(() => 1)) });
    return { phishing: Array.from(out.phishing.data), intent: Array.from(out.intent.data), indicators: Array.from(out.indicators.data), tokens: ids.length };
  }

  /** Raw scores for one message (two views: Task A without headers, Tasks B/C with masked headers). */
  async function score(message) {
    const a = await run(phishingView(message.subject, message.body), manifest.max_len_phishing);
    const b = await run(messageView(message), manifest.max_len_message);
    return { phishing: softmax(a.phishing)[1], intent: softmax(b.intent), indicators: b.indicators.map(sigmoid), tokens: { phishing_view: a.tokens, message_view: b.tokens } };
  }

  /** Sentence occlusion: how much each sentence (max 8) contributes to the phishing score and top intent. */
  async function explain(message, base) {
    const sentences = (message.body.match(/[^.!?।\n]+[.!?।]?/gu) ?? []).map((s) => s.trim()).filter((s) => s.length > 3).slice(0, 8);
    if (sentences.length < 2) return { method: "sentence_occlusion", sentences: [] };
    const top = base.intent.indexOf(Math.max(...base.intent));
    const res = [];
    for (let i = 0; i < sentences.length; i++) {
      const body = sentences.filter((_, j) => j !== i).join(" ");
      const s = await score({ ...message, body });
      res.push({ sentence_index: i, excerpt: sentences[i].slice(0, 120), phishing_delta: +(base.phishing - s.phishing).toFixed(4), intent_delta: +(base.intent[top] - s.intent[top]).toFixed(4) });
    }
    res.sort((x, y) => Math.abs(y.phishing_delta) + Math.abs(y.intent_delta) - Math.abs(x.phishing_delta) - Math.abs(x.intent_delta));
    return { method: "sentence_occlusion", note: "Change in model score when the sentence is removed. Describes the model, not ground truth.", sentences: res.slice(0, 3) };
  }

  return { manifest, onnx_sha256: digest, score, explain };
}
