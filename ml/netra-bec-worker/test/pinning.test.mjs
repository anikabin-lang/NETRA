// The deployment pins the exact model checksum; a different model directory must be refused before loading.
import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadModel } from "../model.mjs";
import { PREPROCESSING_VERSION } from "../normalise.mjs";

test("loadModel refuses a model whose manifest is not the pinned checksum", async () => {
  const dir = mkdtempSync(join(tmpdir(), "netra-bec-pin-"));
  try {
    writeFileSync(join(dir, "manifest.json"), JSON.stringify({ preprocessing: PREPROCESSING_VERSION, onnx_file: "model.onnx", onnx_sha256: "a".repeat(64) }));
    await assert.rejects(loadModel(dir, { expectedSha256: "b".repeat(64) }), /not the pinned deployment version/);
  } finally {
    rmSync(dir, { recursive: true, force: true });
  }
});
