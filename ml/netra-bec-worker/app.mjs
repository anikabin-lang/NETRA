// NETRA-BEC inference worker: HTTP handling, validation, limits and response shaping.
// Advisory output only: the Rust backend is authoritative, and this model is not adopted
// (risk_engine::contracts::MODEL_REGISTRY). Evidence text is never logged.
import { createServer } from "node:http";
import { createHash, timingSafeEqual } from "node:crypto";
import { performance } from "node:perf_hooks";

export const SCHEMA_VERSION = "netra.bec.v1";
const MAX_BODY_BYTES = 64 * 1024;
const ID_RE = /^[A-Za-z0-9._:-]{1,64}$/;
export const LIMITATIONS = [
  "Advisory model signal only. It never approves, blocks or verifies a payment or vendor change.",
  "Scores are not calibrated fraud probabilities.",
  "Phishing head: trained on public English-dominated spam/phishing email (MeAJOR, TREC 2005-2007). Not trained on Hindi or Hinglish.",
  "Intent and indicator heads: trained on Claude-written synthetic NETRA messages with machine-proposed labels; no human-reviewed labels yet.",
  "Whether a bank-detail change is legitimate depends on verified business records, which this model does not see.",
];

export class RequestError extends Error {
  constructor(status, code, message) { super(message); this.status = status; this.code = code; }
}

function onlyKeys(obj, allowed, where) {
  if (obj === null || typeof obj !== "object" || Array.isArray(obj)) throw new RequestError(422, "invalid_type", `${where} must be an object`);
  for (const k of Object.keys(obj)) if (!allowed.includes(k)) throw new RequestError(422, "unknown_field", `${where}.${k} is not allowed`);
}
function str(v, where, max, required = false) {
  if (v === undefined || v === null) { if (required) throw new RequestError(422, "missing_field", `${where} is required`); return null; }
  if (typeof v !== "string" || v.length > max || (required && !v.trim())) throw new RequestError(422, "invalid_field", `${where} must be a string of at most ${max} characters${required ? " and not empty" : ""}`);
  return v;
}

export function validateRequest(body) {
  onlyKeys(body, ["schema_version", "request_id", "message", "explain"], "body");
  if (body.schema_version !== SCHEMA_VERSION) throw new RequestError(422, "schema_version", `schema_version must be ${SCHEMA_VERSION}`);
  if (typeof body.request_id !== "string" || !ID_RE.test(body.request_id)) throw new RequestError(422, "invalid_field", "request_id must match [A-Za-z0-9._:-]{1,64}");
  onlyKeys(body.message, ["from_name", "from_address", "reply_to", "subject", "body"], "message");
  const m = body.message;
  if (body.explain !== undefined && typeof body.explain !== "boolean") throw new RequestError(422, "invalid_field", "explain must be boolean");
  return {
    request_id: body.request_id, explain: body.explain ?? true,
    message: { from_name: str(m.from_name, "message.from_name", 200), from_address: str(m.from_address, "message.from_address", 320),
               reply_to: str(m.reply_to, "message.reply_to", 320), subject: str(m.subject, "message.subject", 500), body: str(m.body, "message.body", 20000, true) },
  };
}

const isProb = (p) => typeof p === "number" && Number.isFinite(p) && p >= 0 && p <= 1;

/** Turn raw scores into the typed, versioned response. Throws if the model output is malformed. */
export function shapeResponse(request_id, scores, model, explanation, ms) {
  const L = model.manifest.labels, T = model.manifest.thresholds;
  if (!isProb(scores.phishing) || scores.intent.length !== L.intent.length || scores.indicators.length !== L.indicators.length
      || !scores.intent.every(isProb) || !scores.indicators.every(isProb) || Math.abs(scores.intent.reduce((a, b) => a + b, 0) - 1) > 1e-3) {
    throw new Error("malformed model output");
  }
  const ranked = scores.intent.map((p, i) => ({ label: L.intent[i], probability: +p.toFixed(4) })).sort((a, b) => b.probability - a.probability);
  const phTh = T.phishing;
  return {
    schema_version: SCHEMA_VERSION, request_id, advisory: true, authoritative: false,
    model: { id: model.manifest.model_id, version: model.manifest.version, onnx_sha256: model.onnx_sha256, registry_status: model.manifest.registry_status,
             preprocessing: model.manifest.preprocessing, backbone: model.manifest.backbone },
    phishing: { label: scores.phishing >= phTh ? "phishing" : "benign", score: +scores.phishing.toFixed(4), threshold: phTh,
                threshold_basis: model.manifest.threshold_basis.phishing, calibrated_probability: false,
                near_threshold: Math.abs(scores.phishing - phTh) < 0.1 },
    intent: { label: ranked[0].label, probability: ranked[0].probability, alternatives: ranked.slice(1, 3), low_confidence: ranked[0].probability < 0.5 },
    indicators: L.indicators.map((label, i) => ({ label, probability: +scores.indicators[i].toFixed(4), threshold: T.indicators[label], present: scores.indicators[i] >= T.indicators[label] })),
    explanation, input_tokens: scores.tokens, limitations: LIMITATIONS, timing_ms: Math.round(ms),
  };
}

function tokenMatches(header, token) {
  const presented = (header ?? "").startsWith("Bearer ") ? header.slice(7) : "";
  return timingSafeEqual(createHash("sha256").update(presented).digest(), createHash("sha256").update(token).digest());
}

/** deps: { getModel() -> model|null, loadState() -> "loading"|"ready"|"failed", token, timeoutMs, maxQueue, log } */
export function createWorker({ getModel, loadState, token, timeoutMs = 10000, maxQueue = 4, log = () => {} }) {
  if (!token || token.length < 32) throw new Error("NETRA_BEC_WORKER_TOKEN must be at least 32 characters");
  let chain = Promise.resolve();
  let pending = 0;
  const send = (res, status, obj) => {
    const body = JSON.stringify(obj);
    res.writeHead(status, { "content-type": "application/json", "cache-control": "no-store", "content-length": Buffer.byteLength(body) });
    res.end(body);
  };
  const problem = (res, status, code, message) => send(res, status, { schema_version: SCHEMA_VERSION, error: { code, message } });

  return createServer(async (req, res) => {
    const started = performance.now();
    const done = (status) => log({ event: "request", path: req.url, status, ms: Math.round(performance.now() - started) }); // never content
    try {
      if (req.method === "GET" && req.url === "/healthz") {
        const m = getModel();
        send(res, 200, { status: loadState(), schema_version: SCHEMA_VERSION, model: m ? { id: m.manifest.model_id, version: m.manifest.version, onnx_sha256: m.onnx_sha256 } : null, queue: pending });
        return done(200);
      }
      if (req.url !== "/v1/infer") return problem(res, 404, "not_found", "unknown path"), done(404);
      if (req.method !== "POST") return problem(res, 405, "method_not_allowed", "use POST"), done(405);
      if (!tokenMatches(req.headers.authorization, token)) return problem(res, 401, "unauthenticated", "missing or invalid bearer token"), done(401);
      if (!(req.headers["content-type"] ?? "").startsWith("application/json")) return problem(res, 415, "unsupported_media_type", "use application/json"), done(415);
      const chunks = [];
      let size = 0;
      for await (const c of req) {
        size += c.length;
        if (size > MAX_BODY_BYTES) return problem(res, 413, "payload_too_large", `max ${MAX_BODY_BYTES} bytes`), done(413);
        chunks.push(c);
      }
      let parsed;
      try { parsed = JSON.parse(Buffer.concat(chunks).toString("utf8")); } catch { return problem(res, 400, "bad_json", "body is not valid JSON"), done(400); }
      const { request_id, message, explain } = validateRequest(parsed);
      const model = getModel();
      if (!model) return problem(res, 503, "model_unavailable", `model is ${loadState()}`), done(503);
      if (pending >= maxQueue) return problem(res, 503, "busy", "worker queue full; retry later"), done(503);
      pending += 1;
      const t0 = performance.now();
      const run = chain.then(async () => { const s = await model.score(message); const e = explain ? await model.explain(message, s) : null; return { s, e }; });
      chain = run.catch(() => {}).finally(() => { pending -= 1; });
      let timer;
      const timeout = new Promise((_, rej) => { timer = setTimeout(() => rej(new RequestError(504, "timeout", `no result within ${timeoutMs} ms`)), timeoutMs); });
      const { s, e } = await Promise.race([run, timeout]).finally(() => clearTimeout(timer));
      send(res, 200, shapeResponse(request_id, s, model, e, performance.now() - t0));
      return done(200);
    } catch (err) {
      if (err instanceof RequestError) return problem(res, err.status, err.code, err.message), done(err.status);
      log({ event: "error", kind: err?.name ?? "Error" });
      return problem(res, 500, "inference_failed", "inference failed"), done(500);
    }
  });
}
