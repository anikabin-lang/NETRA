// Real-model parity (runs only when NETRA_BEC_MODEL_DIR points at an exported bundle):
// the worker's JS tokenizer must produce the exact Python token ids, and ONNX logits must match the
// reference logits recorded at export time (parity_fixture.json).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import * as ort from "onnxruntime-node";
import { Tokenizer } from "@huggingface/tokenizers";
import { truncateIds, loadModel } from "../model.mjs";

const dir = process.env.NETRA_BEC_MODEL_DIR;
test("tokenizer and ONNX parity with the Python export", { skip: !dir && "NETRA_BEC_MODEL_DIR not set" }, async () => {
  const fx = JSON.parse(readFileSync(join(dir, "parity_fixture.json"), "utf8"));
  const tok = new Tokenizer(JSON.parse(readFileSync(join(dir, "tokenizer.json"), "utf8")), JSON.parse(readFileSync(join(dir, "tokenizer_config.json"), "utf8")));
  const session = await ort.InferenceSession.create(join(dir, "model.onnx"));
  let mismatches = 0, maxDiff = 0;
  for (const c of fx) {
    const ids = truncateIds(tok.encode(c.text).ids, c.max_len);
    if (JSON.stringify(ids) !== JSON.stringify(c.ids)) { mismatches++; continue; }
    const t = (a) => new ort.Tensor("int64", BigInt64Array.from(a.map(BigInt)), [1, a.length]);
    const out = await session.run({ input_ids: t(ids), attention_mask: t(ids.map(() => 1)) });
    for (const [k, ref] of [["phishing", c.phishing_logits], ["intent", c.intent_logits], ["indicators", c.indicator_logits]]) {
      Array.from(out[k].data).forEach((v, i) => { maxDiff = Math.max(maxDiff, Math.abs(v - ref[i])); });
    }
  }
  console.log(JSON.stringify({ cases: fx.length, tokenizer_mismatches: mismatches, max_abs_logit_diff: maxDiff }));
  assert.equal(mismatches, 0);
  assert.ok(maxDiff < 1e-3, `max diff ${maxDiff}`);
});

test("loadModel verifies the checksum and returns real predictions", { skip: !dir && "NETRA_BEC_MODEL_DIR not set" }, async () => {
  const m = await loadModel(dir);
  const s = await m.score({ subject: "Change of bank details", body: "Please pay invoice 4471 to our new account from today.", from_address: "a@b.example" });
  assert.ok(s.phishing >= 0 && s.phishing <= 1);
  assert.equal(s.intent.length, m.manifest.labels.intent.length);
  assert.ok(Math.abs(s.intent.reduce((a, b) => a + b, 0) - 1) < 1e-4);
});
