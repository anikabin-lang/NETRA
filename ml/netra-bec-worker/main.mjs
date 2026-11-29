// Start the NETRA-BEC worker: NETRA_BEC_WORKER_TOKEN=... NETRA_BEC_MODEL_DIR=... node main.mjs
// Binds to 127.0.0.1 only. The model loads in the background; /healthz reports loading/ready/failed.
import { createWorker } from "./app.mjs";
import { loadModel } from "./model.mjs";

const token = process.env.NETRA_BEC_WORKER_TOKEN;
const dir = process.env.NETRA_BEC_MODEL_DIR;
const port = Number(process.env.NETRA_BEC_WORKER_PORT ?? 8788);
if (!dir) { console.error("NETRA_BEC_MODEL_DIR is required"); process.exit(2); }
let model = null;
let state = "loading";
const log = (o) => console.log(JSON.stringify({ ts: new Date().toISOString(), ...o }));
const server = createWorker({ getModel: () => model, loadState: () => state, token, log,
  timeoutMs: Number(process.env.NETRA_BEC_TIMEOUT_MS ?? 10000), maxQueue: Number(process.env.NETRA_BEC_MAX_QUEUE ?? 4) });
server.listen(port, "127.0.0.1", () => log({ event: "listening", port }));
loadModel(dir, { threads: Number(process.env.NETRA_BEC_THREADS ?? 4), expectedSha256: process.env.NETRA_BEC_EXPECTED_SHA256 || null })
  .then((m) => { model = m; state = "ready"; log({ event: "model_ready", version: m.manifest.version, rss_mb: Math.round(process.memoryUsage().rss / 2 ** 20) }); })
  .catch((e) => { state = "failed"; log({ event: "model_failed", message: String(e.message) }); });
for (const sig of ["SIGINT", "SIGTERM"]) process.on(sig, () => server.close(() => process.exit(0)));
