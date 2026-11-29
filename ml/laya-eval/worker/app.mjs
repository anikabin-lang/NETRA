// NETRA Laya SHADOW worker: HTTP handling, validation and limits (no model code here,
// so it can be tested with a stub). See README.md.
//
// SHADOW MODE: outputs are experimental research signals. They must not influence
// NETRA's authoritative risk score, approvals or vendor records, and are not
// validated fraud probabilities.
import { createServer } from "node:http";
import { createHash, timingSafeEqual } from "node:crypto";
import { performance } from "node:perf_hooks";

export const SCHEMA_VERSION = "netra.laya-shadow.v1";
export const NOTICE =
  "Experimental shadow output from an evaluated-but-not-adopted model. Not a validated fraud probability. Must not influence risk decisions, approvals or vendor records.";
const MAX_BODY_BYTES = 32 * 1024;
const ID_RE = /^[A-Za-z0-9._:-]{1,64}$/;

export class RequestError extends Error {
  constructor(status, code, message) {
    super(message);
    this.status = status;
    this.code = code;
  }
}

function onlyKeys(obj, allowed, where) {
  if (obj === null || typeof obj !== "object" || Array.isArray(obj)) throw new RequestError(422, "invalid_type", `${where} must be an object`);
  for (const k of Object.keys(obj)) if (!allowed.includes(k)) throw new RequestError(422, "unknown_field", `${where}.${k} is not allowed`);
}

function str(v, where, { max, required = false, nullable = true }) {
  if (v === undefined || (v === null && nullable)) {
    if (required) throw new RequestError(422, "missing_field", `${where} is required`);
    return null;
  }
  if (typeof v !== "string" || v.length > max || (required && !v.trim())) {
    throw new RequestError(422, "invalid_field", `${where} must be a string of at most ${max} characters`);
  }
  return v;
}

/** Validate and normalise a shadow inference request. Throws RequestError. */
export function validateRequest(body) {
  onlyKeys(body, ["request_id", "evidence"], "body");
  if (typeof body.request_id !== "string" || !ID_RE.test(body.request_id)) {
    throw new RequestError(422, "invalid_field", "request_id must match [A-Za-z0-9._:-]{1,64}");
  }
  onlyKeys(body.evidence, ["message", "extracted"], "evidence");
  onlyKeys(body.evidence.message, ["from_address", "subject", "body"], "evidence.message");
  const m = body.evidence.message;
  const message = {
    from_address: str(m.from_address, "evidence.message.from_address", { max: 254 }),
    subject: str(m.subject, "evidence.message.subject", { max: 300 }),
    body: str(m.body, "evidence.message.body", { max: 8000, required: true, nullable: false }),
  };
  let extracted = null;
  if (body.evidence.extracted !== undefined && body.evidence.extracted !== null) {
    const e = body.evidence.extracted;
    onlyKeys(e, ["sender_domain", "reply_to_domain", "mentions_new_beneficiary", "invoice_number", "amount_minor", "currency"], "evidence.extracted");
    extracted = {
      sender_domain: str(e.sender_domain, "evidence.extracted.sender_domain", { max: 253 }),
      reply_to_domain: str(e.reply_to_domain, "evidence.extracted.reply_to_domain", { max: 253 }),
      mentions_new_beneficiary: e.mentions_new_beneficiary ?? null,
      invoice_number: str(e.invoice_number, "evidence.extracted.invoice_number", { max: 64 }),
      amount_minor: e.amount_minor ?? null,
      currency: str(e.currency, "evidence.extracted.currency", { max: 3 }),
    };
    if (extracted.mentions_new_beneficiary !== null && typeof extracted.mentions_new_beneficiary !== "boolean") {
      throw new RequestError(422, "invalid_field", "evidence.extracted.mentions_new_beneficiary must be boolean");
    }
    if (extracted.amount_minor !== null && !(Number.isSafeInteger(extracted.amount_minor) && extracted.amount_minor >= 0)) {
      throw new RequestError(422, "invalid_field", "evidence.extracted.amount_minor must be a non-negative integer (minor units)");
    }
  }
  return { request_id: body.request_id, state: extracted ? { message, extracted } : { message } };
}

/** Check a model answer set before returning it (defends against a malformed backend). */
export function validateAnswers(answers, questionSet) {
  for (const [qid, q] of Object.entries(questionSet.questions)) {
    const a = answers[qid];
    if (!a) throw new Error(`missing answer ${qid}`);
    const probs = q.type === "noul" ? null : Object.values(a.probabilities ?? {});
    if (probs) {
      const sum = probs.reduce((s, p) => s + p, 0);
      if (probs.some((p) => !(p >= 0 && p <= 1)) || Math.abs(sum - 1) > 0.01) throw new Error(`bad probabilities for ${qid}`);
    } else if (!(a.noul >= 0 && a.noul <= 1)) {
      throw new Error(`bad noul for ${qid}`);
    }
  }
}

function tokenMatches(header, token) {
  const presented = (header ?? "").startsWith("Bearer ") ? header.slice(7) : "";
  const a = createHash("sha256").update(presented).digest();
  const b = createHash("sha256").update(token).digest();
  return timingSafeEqual(a, b);
}

/**
 * Build the HTTP server.
 * deps: { infer(state) -> Promise<{answers}>, token, questionSet, model, timeoutMs, maxQueue, log }
 */
export function createWorker({ infer, token, questionSet, model, timeoutMs = 15000, maxQueue = 4, log = () => {} }) {
  if (!token || token.length < 32) throw new Error("LAYA_WORKER_TOKEN must be at least 32 characters");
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
    const done = (status, extra = {}) => log({ event: "request", path: req.url, status, ms: Math.round(performance.now() - started), ...extra });
    try {
      if (req.method === "GET" && req.url === "/healthz") {
        send(res, 200, { status: "ok", mode: "shadow", question_set: questionSet.id, model });
        return done(200);
      }
      if (req.url !== "/v1/shadow/infer") return problem(res, 404, "not_found", "unknown path"), done(404);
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
      try {
        parsed = JSON.parse(Buffer.concat(chunks).toString("utf8"));
      } catch {
        return problem(res, 400, "bad_json", "body is not valid JSON"), done(400);
      }
      const { request_id, state } = validateRequest(parsed);

      if (pending >= maxQueue) return problem(res, 503, "busy", "worker queue full; retry later"), done(503);
      pending += 1;
      const run = chain.then(() => infer(state));
      chain = run.catch(() => {}).finally(() => { pending -= 1; });
      let timer;
      const timeout = new Promise((_, rej) => { timer = setTimeout(() => rej(new RequestError(504, "timeout", `no result within ${timeoutMs} ms`)), timeoutMs); });
      const result = await Promise.race([run, timeout]).finally(() => clearTimeout(timer));
      validateAnswers(result.answers, questionSet);
      send(res, 200, {
        schema_version: SCHEMA_VERSION, mode: "shadow", notice: NOTICE, request_id, model, question_set: questionSet.id,
        answers: result.answers, latency_ms: Math.round(performance.now() - started),
      });
      return done(200);
    } catch (err) {
      if (err instanceof RequestError) return problem(res, err.status, err.code, err.message), done(err.status, { code: err.code });
      // Never echo internals or evidence.
      problem(res, 500, "internal", "inference failed");
      return done(500, { error: err?.name ?? "Error" });
    }
  });
}
