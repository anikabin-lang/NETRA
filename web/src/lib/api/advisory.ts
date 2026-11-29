/**
 * NETRA-BEC message advisory (`POST /api/v1/businesses/{id}/advisory/message`).
 * The response separates model predictions (advisory, never authoritative) from
 * verified business context and from the authoritative risk assessment.
 */
import { apiFetch, type ApiFetchOptions } from "./client";

type Opts = Pick<ApiFetchOptions, "baseUrl" | "fetchImpl">;

export interface MessageInput {
  from_name?: string;
  from_address?: string;
  reply_to?: string;
  subject?: string;
  body: string;
  /** Optional: the registered vendor the message claims to come from. */
  vendor_id?: string;
}

export interface LabelProbability {
  label: string;
  probability: number;
}

export interface IndicatorPrediction extends LabelProbability {
  threshold: number;
  present: boolean;
}

export interface ModelAdvisory {
  request_id: string;
  authoritative: false;
  model: { id: string; version: string; registry_status: string; onnx_sha256: string; backbone: string; preprocessing: string };
  phishing: {
    label: "benign" | "phishing";
    score: number;
    threshold: number;
    threshold_basis: string;
    calibrated_probability: false;
    near_threshold: boolean;
  };
  intent: { label: string; probability: number; alternatives: LabelProbability[]; low_confidence: boolean };
  indicators: IndicatorPrediction[];
  explanation: {
    method: string;
    note?: string | null;
    sentences: { sentence_index: number; excerpt: string; phishing_delta: number; intent_delta: number }[];
  } | null;
  limitations: string[];
  worker_timing_ms: number;
}

export type FindingSource = "verified_record" | "deterministic_rule" | "extraction" | "model";

export interface Finding {
  code: string;
  category: string;
  severity: "info" | "attention" | "high";
  status: "consistent" | "requires_verification" | "insufficient_information" | "informational";
  explanation: string;
  evidence_ref: string | null;
  vendor_id: string | null;
  payment_method_id: string | null;
  source: FindingSource;
  requires_human_verification: boolean;
  context_anomaly: string | null;
}

export type ContextOutcome = "requires_verification" | "no_discrepancy_found" | "insufficient_context";

/** Deterministic comparison of the evidence with verified vendor records (not a model output). */
export interface BusinessContextReport {
  status: "evaluated";
  outcome: ContextOutcome;
  summary: string;
  vendor: { id: string; display_name: string; legal_name: string; status: string; onboarding_status: string; match_basis: string[] } | null;
  candidate_vendors: { id: string; display_name: string }[];
  sender: string | null;
  sender_domain: string | null;
  sender_result: string;
  active_payment_methods: { id: string; method_type: string; display_masked: string; ifsc: string | null; beneficiary_name: string; version: number; status: string }[];
  proposed_payment_details: { kind: string; display: string; source: string; evidence_ref: string; needs_manual_confirmation: boolean; comparison: string }[];
  invoice_references: string[];
  amounts_minor: number[];
  recorded_payment_count: number;
  findings: Finding[];
  context_anomalies: { anomaly: string; value: "present" | "absent" | "not_assessable" }[];
  missing_information: string[];
  recommended_next_steps: string[];
  model_signals_used_in_outcome: false;
  basis: string;
}

export type BusinessContext = { status: "not_available"; reason: string } | BusinessContextReport;

export type RiskAssessment =
  | { status: "not_computed"; reason: string }
  | { status: "rules_only"; outcome: ContextOutcome; explanation: string; model_signals_used: false; note: string };

export interface MessageAdvisoryResponse {
  model_advisory: ModelAdvisory;
  business_context: BusinessContext;
  risk_assessment: RiskAssessment;
}

export async function requestMessageAdvisory(
  csrfToken: string,
  businessId: string,
  input: MessageInput,
  opts: Opts = {},
): Promise<MessageAdvisoryResponse> {
  const json = Object.fromEntries(Object.entries(input).filter(([, v]) => typeof v === "string" && v.trim() !== ""));
  return (
    await apiFetch<MessageAdvisoryResponse>(`api/v1/businesses/${encodeURIComponent(businessId)}/advisory/message`, {
      ...opts,
      method: "POST",
      csrfToken,
      json,
    })
  ).data;
}

/** Human-readable label for a taxonomy id. */
export function humanise(label: string): string {
  return label.replaceAll("_", " ").replace(/^\w/, (c) => c.toUpperCase());
}

// ---------------------------------------------------------------- evidence upload

export interface FieldCandidate {
  field: string;
  raw: string;
  normalized: string | number | null;
  page: number;
  bbox: number[] | null;
  source: string;
  engine: string | null;
  confidence: number | null;
  verification_status: "unverified" | "requires_human_confirmation";
  checks: Record<string, unknown>;
}

export interface DocumentExtraction {
  sha256: string;
  bytes: number;
  detected_type: string;
  status: "processed" | "partially_processed" | "unsupported" | "failed" | "requires_review";
  pages: {
    page: number;
    source: string;
    lines: { text: string; bbox?: number[] | null; confidence?: number | null }[];
    qr_codes: { payload: string; kind: string; bbox: number[] }[];
    mean_confidence: number | null;
  }[];
  text: string;
  field_candidates: FieldCandidate[];
  tables: { page: number; rows: { cells: string[] }[] }[];
  urls: { url: string; fetched: false }[];
  email?: { from: string; reply_to: string | null; subject: string; date: string | null } | null;
  ocr_engine: Record<string, unknown> | null;
  processing_ms: number;
}

export type AdvisoryOutcome =
  | { status: "ok"; advisory: ModelAdvisory }
  | { status: "no_text"; reason: string }
  | { status: "unavailable"; reason: string };

export interface EvidenceAdvisoryResponse {
  evidence: { sha256: string; bytes: number; detected_type: string; filename: string | null };
  document: DocumentExtraction;
  model_advisory: AdvisoryOutcome;
  business_context: BusinessContext;
  risk_assessment: RiskAssessment;
}

export const MAX_EVIDENCE_BYTES = 15 * 1024 * 1024;
export const EVIDENCE_ACCEPT = ".pdf,.png,.jpg,.jpeg,.webp,.eml,application/pdf,image/png,image/jpeg,image/webp,message/rfc822";

export async function submitEvidence(
  csrfToken: string,
  businessId: string,
  file: File,
  languages: "en" | "en,hi" = "en,hi",
  opts: Opts = {},
  vendorId?: string,
): Promise<EvidenceAdvisoryResponse> {
  const body = new FormData();
  body.append("languages", languages);
  if (vendorId) body.append("vendor_id", vendorId);
  body.append("file", file, file.name);
  return (
    await apiFetch<EvidenceAdvisoryResponse>(`api/v1/businesses/${encodeURIComponent(businessId)}/advisory/evidence`, {
      ...opts,
      method: "POST",
      csrfToken,
      body,
    })
  ).data;
}
