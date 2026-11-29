/**
 * Vendor Intelligence API (`/api/v1/businesses/{id}/vendors…`, `…/payment-change-requests…`).
 *
 * Payment details only ever arrive masked (e.g. `XXXXXXXX9012`); the full account number is sent
 * once, when a change is requested or confirmed, and is never returned. Money is integer paise.
 */
import { apiFetch, type ApiFetchOptions } from "./client";

type Opts = Pick<ApiFetchOptions, "baseUrl" | "fetchImpl">;

const base = (businessId: string) => `api/v1/businesses/${encodeURIComponent(businessId)}`;
const vendorBase = (businessId: string, vendorId: string) => `${base(businessId)}/vendors/${encodeURIComponent(vendorId)}`;

export type VendorStatus = "active" | "inactive" | "suspended";
export type IdentityStatus = "unverified" | "pending_verification" | "verified" | "rejected" | "expired" | "revoked";

export interface Vendor {
  id: string;
  legal_name: string;
  display_name: string;
  vendor_code: string | null;
  gstin: string | null;
  gstin_status: "format_validated" | "internally_verified" | null;
  contact_email: string | null;
  contact_phone: string | null;
  address: string | null;
  notes: string | null;
  status: VendorStatus;
  status_reason: string | null;
  onboarding_status: "pending" | "completed";
  onboarded_by_name: string | null;
  onboarded_at: string | null;
  created_by: string;
  created_by_name: string;
  created_at: string;
  updated_at: string;
  row_version: number;
}

export interface VendorListItem {
  id: string;
  display_name: string;
  legal_name: string;
  vendor_code: string | null;
  gstin_status: string | null;
  status: VendorStatus;
  onboarding_status: string;
  verified_domains: string[];
  verified_contacts: number;
  active_payment_methods: number;
  pending_payment_change: boolean;
  needs_verification: boolean;
}

export interface VendorSummary {
  total_vendors: number;
  active_vendors: number;
  inactive_vendors: number;
  suspended_vendors: number;
  pending_onboarding: number;
  pending_payment_changes: number;
  awaiting_approval: number;
  vendors_needing_verification: number;
}

export interface Contact {
  id: string;
  kind: "email" | "phone";
  contact_name: string | null;
  role_title: string | null;
  value: string;
  normalized_value: string;
  verification_status: IdentityStatus;
  verification_method: string | null;
  verified_by: string | null;
  verified_by_name: string | null;
  verified_at: string | null;
  review_due_at: string | null;
  notes: string | null;
  created_by: string;
  created_by_name: string;
  created_at: string;
}

export interface Domain {
  id: string;
  domain: string;
  domain_unicode: string;
  allow_subdomains: boolean;
  verification_status: IdentityStatus;
  verification_method: string | null;
  verified_by: string | null;
  verified_by_name: string | null;
  verified_at: string | null;
  review_due_at: string | null;
  notes: string | null;
  created_by: string;
  created_by_name: string;
  created_at: string;
}

export type MethodStatus = "pending_verification" | "active" | "superseded" | "rejected" | "cancelled" | "revoked";

export interface PaymentMethod {
  id: string;
  vendor_id: string;
  lineage_id: string;
  version: number;
  supersedes_id: string | null;
  method_type: "bank_account" | "upi";
  purpose: string;
  is_primary: boolean;
  status: MethodStatus;
  beneficiary_name: string;
  bank_name: string | null;
  ifsc: string | null;
  display_masked: string;
  created_by_name: string;
  created_at: string;
  verified_by_name: string | null;
  verified_at: string | null;
  approved_by_name: string | null;
  approved_at: string | null;
  effective_at: string | null;
  superseded_at: string | null;
  status_reason: string | null;
  evidence_sha256: string | null;
}

export type ChangeStatus = "verification_pending" | "awaiting_approval" | "approved" | "rejected" | "cancelled" | "expired";

export interface ChangeRequest {
  id: string;
  vendor_id: string;
  vendor_display_name: string;
  change_type: "add_payment_method" | "replace_payment_method";
  status: ChangeStatus;
  reason: string;
  request_channel: string;
  evidence_sha256: string | null;
  evidence_note: string | null;
  requested_by: string;
  requested_by_name: string;
  requested_at: string;
  verified_by: string | null;
  verified_by_name: string | null;
  verified_at: string | null;
  verification_method: string | null;
  verification_contact_id: string | null;
  verification_contact_label: string | null;
  verification_notes: string | null;
  details_confirmed: boolean;
  decided_by: string | null;
  decided_by_name: string | null;
  decided_at: string | null;
  decision_reason: string | null;
  expires_at: string;
  row_version: number;
  proposed: PaymentMethod | null;
  previous: PaymentMethod | null;
  viewer: { can_verify: boolean; can_approve: boolean; can_reject: boolean; can_cancel: boolean; note: string | null };
  disclaimer: string;
  warnings?: string[];
}

export interface PaymentRecord {
  id: string;
  vendor_id: string;
  amount_minor: number;
  currency: string;
  paid_on: string;
  invoice_reference: string | null;
  payment_method_id: string | null;
  payment_method_display: string | null;
  payment_method_version: number | null;
  transaction_reference_masked: string | null;
  payment_status: "completed" | "failed" | "reversed" | "unknown";
  source: "user_entered" | "imported";
  verification_status: "unverified" | "verified";
  verified_by_name: string | null;
  verified_at: string | null;
  record_status: "current" | "corrected" | "voided";
  corrects_id: string | null;
  correction_reason: string | null;
  status_reason: string | null;
  notes: string | null;
  created_by: string;
  created_by_name: string;
  created_at: string;
}

export interface ActivityEvent {
  id: string;
  action: string;
  resource_type: string;
  actor_name: string | null;
  metadata: Record<string, unknown>;
  created_at: string;
}

export interface VerificationEvent {
  id: string;
  subject_type: string;
  subject_id: string;
  action: string;
  method: string | null;
  notes: string | null;
  actor_name: string;
  created_at: string;
}

// ------------------------------------------------------------------------------------- formatting

/** Integer paise → "₹2,45,000.50" (Indian digit grouping). No floating point. */
export function formatPaise(paise: number, currency = "INR"): string {
  if (!Number.isSafeInteger(paise)) return "—";
  const negative = paise < 0;
  const abs = Math.abs(paise);
  const rupees = Math.floor(abs / 100).toString();
  const p = (abs % 100).toString().padStart(2, "0");
  let grouped = rupees;
  if (rupees.length > 3) {
    const head = rupees.slice(0, -3);
    const tail = rupees.slice(-3);
    grouped = `${head.replace(/\B(?=(\d{2})+(?!\d))/g, ",")},${tail}`;
  }
  const symbol = currency === "INR" ? "₹" : `${currency} `;
  return `${negative ? "-" : ""}${symbol}${grouped}.${p}`;
}

/** "2,45,000.50" → 24500050 paise, or null when not a valid positive amount. String arithmetic only. */
export function parseRupeesToPaise(raw: string): number | null {
  const t = raw.replaceAll(",", "").replaceAll(" ", "").replace(/^₹/, "");
  const m = /^(\d{1,13})(?:\.(\d{1,2}))?$/.exec(t);
  if (!m) return null;
  const paise = Number(m[1]) * 100 + Number((m[2] ?? "").padEnd(2, "0"));
  return Number.isSafeInteger(paise) && paise > 0 ? paise : null;
}

export const STATUS_LABELS: Record<string, string> = {
  unverified: "Unverified",
  pending_verification: "Pending verification",
  verified: "Verified",
  rejected: "Rejected",
  expired: "Expired",
  revoked: "Revoked",
  active: "Active",
  inactive: "Inactive",
  suspended: "Suspended",
  superseded: "Superseded (history)",
  cancelled: "Cancelled",
  verification_pending: "Waiting for verification",
  awaiting_approval: "Waiting for approval",
  approved: "Approved",
  format_validated: "Format checked only",
  internally_verified: "Verified by your team",
};

export const label = (s: string | null | undefined) => (s ? (STATUS_LABELS[s] ?? s.replaceAll("_", " ")) : "—");

export const IDENTITY_METHODS = [
  ["callback_known_number", "Called a number already on file"],
  ["in_person", "In person"],
  ["existing_contract", "Matches a signed contract"],
  ["signed_letter", "Signed letter on letterhead"],
  ["video_call", "Video call"],
  ["other", "Other (explain in notes)"],
] as const;

export const CHANGE_METHODS = [
  ["callback_known_number", "Call-back to a verified phone number"],
  ["verified_email_thread", "Reply from a verified email address"],
  ["in_person", "In person"],
  ["video_call", "Video call with a known contact"],
] as const;

export const REQUEST_CHANNELS = [
  ["email", "Email"],
  ["phone", "Phone call"],
  ["letter", "Letter"],
  ["in_person", "In person"],
  ["messaging_app", "Messaging app"],
  ["vendor_portal", "Vendor portal"],
  ["other", "Other"],
] as const;

// ------------------------------------------------------------------------------------------ calls

async function get<T>(path: string, opts: Opts): Promise<T> {
  return (await apiFetch<T>(path, opts)).data;
}

async function send<T>(csrf: string, method: string, path: string, json: unknown, opts: Opts): Promise<T> {
  return (await apiFetch<T>(path, { ...opts, method, csrfToken: csrf, json })).data;
}

export interface VendorQuery {
  q?: string;
  status?: string;
  verification?: string;
  limit?: number;
  offset?: number;
}

export async function listVendors(businessId: string, query: VendorQuery = {}, opts: Opts = {}) {
  const params = new URLSearchParams();
  for (const [k, v] of Object.entries(query)) if (v !== undefined && v !== "") params.set(k, String(v));
  const qs = params.toString();
  return get<{ vendors: VendorListItem[]; total: number; limit: number; offset: number }>(
    `${base(businessId)}/vendors${qs ? `?${qs}` : ""}`,
    opts,
  );
}

export const vendorSummary = (businessId: string, opts: Opts = {}) => get<VendorSummary>(`${base(businessId)}/vendor-summary`, opts);

export interface NewVendor {
  legal_name: string;
  display_name?: string;
  vendor_code?: string;
  gstin?: string;
  contact_email?: string;
  contact_phone?: string;
  address?: string;
  notes?: string;
  confirm_not_duplicate?: boolean;
}

export function createVendor(csrf: string, businessId: string, v: NewVendor, opts: Opts = {}) {
  const json = Object.fromEntries(Object.entries(v).filter(([, x]) => x !== undefined && x !== ""));
  return send<Vendor>(csrf, "POST", `${base(businessId)}/vendors`, json, opts);
}

export const getVendor = (businessId: string, vendorId: string, opts: Opts = {}) => get<Vendor>(vendorBase(businessId, vendorId), opts);

export const updateVendor = (csrf: string, businessId: string, vendorId: string, patch: Record<string, unknown>, opts: Opts = {}) =>
  send<Vendor>(csrf, "PATCH", vendorBase(businessId, vendorId), patch, opts);

export const changeVendorStatus = (csrf: string, businessId: string, vendorId: string, body: { status: VendorStatus; reason?: string; row_version: number }, opts: Opts = {}) =>
  send<Vendor>(csrf, "POST", `${vendorBase(businessId, vendorId)}/status`, body, opts);

export const completeOnboarding = (csrf: string, businessId: string, vendorId: string, body: { method: string; notes?: string; gstin_internally_verified: boolean; row_version: number }, opts: Opts = {}) =>
  send<Vendor>(csrf, "POST", `${vendorBase(businessId, vendorId)}/onboarding/complete`, body, opts);

export const listContacts = async (businessId: string, vendorId: string, opts: Opts = {}) =>
  (await get<{ contacts: Contact[] }>(`${vendorBase(businessId, vendorId)}/contacts`, opts)).contacts;

export const addContact = (csrf: string, businessId: string, vendorId: string, body: { kind: string; value: string; contact_name?: string; role_title?: string; notes?: string }, opts: Opts = {}) =>
  send<Contact>(csrf, "POST", `${vendorBase(businessId, vendorId)}/contacts`, body, opts);

export const listDomains = async (businessId: string, vendorId: string, opts: Opts = {}) =>
  (await get<{ domains: Domain[] }>(`${vendorBase(businessId, vendorId)}/domains`, opts)).domains;

export const addDomain = (csrf: string, businessId: string, vendorId: string, body: { domain: string; allow_subdomains: boolean; notes?: string }, opts: Opts = {}) =>
  send<Domain>(csrf, "POST", `${vendorBase(businessId, vendorId)}/domains`, body, opts);

export function verifyIdentity(csrf: string, businessId: string, vendorId: string, kind: "contacts" | "domains", id: string, body: { method: string; notes?: string }, opts: Opts = {}) {
  return send<Contact | Domain>(csrf, "POST", `${vendorBase(businessId, vendorId)}/${kind}/${encodeURIComponent(id)}/verify`, body, opts);
}

export function setIdentityStatus(csrf: string, businessId: string, vendorId: string, kind: "contacts" | "domains", id: string, body: { status: string; reason: string }, opts: Opts = {}) {
  return send<Contact | Domain>(csrf, "POST", `${vendorBase(businessId, vendorId)}/${kind}/${encodeURIComponent(id)}/status`, body, opts);
}

export const listPaymentMethods = async (businessId: string, vendorId: string, opts: Opts = {}) =>
  (await get<{ payment_methods: PaymentMethod[] }>(`${vendorBase(businessId, vendorId)}/payment-methods`, opts)).payment_methods;

export interface NewChangeRequest {
  change_type: "add_payment_method" | "replace_payment_method";
  previous_payment_method_id?: string;
  method_type: "bank_account" | "upi";
  beneficiary_name: string;
  bank_name?: string;
  ifsc?: string;
  account_number?: string;
  upi_id?: string;
  reason: string;
  request_channel: string;
  evidence_sha256?: string;
  evidence_note?: string;
}

export function createChangeRequest(csrf: string, businessId: string, vendorId: string, body: NewChangeRequest, opts: Opts = {}) {
  const json = Object.fromEntries(Object.entries(body).filter(([, x]) => x !== undefined && x !== ""));
  return send<ChangeRequest>(csrf, "POST", `${vendorBase(businessId, vendorId)}/payment-change-requests`, json, opts);
}

export const listVendorChangeRequests = async (businessId: string, vendorId: string, status = "all", opts: Opts = {}) =>
  (await get<{ change_requests: ChangeRequest[] }>(`${vendorBase(businessId, vendorId)}/payment-change-requests?status=${encodeURIComponent(status)}`, opts)).change_requests;

export const listChangeRequests = async (businessId: string, status = "open", opts: Opts = {}) =>
  (await get<{ change_requests: ChangeRequest[] }>(`${base(businessId)}/payment-change-requests?status=${encodeURIComponent(status)}`, opts)).change_requests;

const crPath = (businessId: string, id: string, action: string) => `${base(businessId)}/payment-change-requests/${encodeURIComponent(id)}/${action}`;

export const verifyChangeRequest = (csrf: string, businessId: string, id: string, body: { method: string; trusted_contact_id: string; confirmed_account_number?: string; confirmed_upi_id?: string; notes?: string; row_version: number }, opts: Opts = {}) =>
  send<ChangeRequest>(csrf, "POST", crPath(businessId, id, "verify"), body, opts);

export const approveChangeRequest = (csrf: string, businessId: string, id: string, body: { row_version: number; note?: string }, opts: Opts = {}) =>
  send<ChangeRequest>(csrf, "POST", crPath(businessId, id, "approve"), body, opts);

export const rejectChangeRequest = (csrf: string, businessId: string, id: string, body: { reason: string; row_version: number }, opts: Opts = {}) =>
  send<ChangeRequest>(csrf, "POST", crPath(businessId, id, "reject"), body, opts);

export const cancelChangeRequest = (csrf: string, businessId: string, id: string, body: { reason: string; row_version: number }, opts: Opts = {}) =>
  send<ChangeRequest>(csrf, "POST", crPath(businessId, id, "cancel"), body, opts);

export const listPaymentRecords = async (businessId: string, vendorId: string, includeHistory = false, opts: Opts = {}) =>
  get<{ payment_records: PaymentRecord[]; provenance: string }>(`${vendorBase(businessId, vendorId)}/payment-records${includeHistory ? "?include_history=true" : ""}`, opts);

export interface NewPaymentRecord {
  amount_minor: number;
  paid_on: string;
  invoice_reference?: string;
  payment_method_id?: string;
  transaction_reference?: string;
  payment_status: string;
  notes?: string;
  confirm_duplicate_invoice?: boolean;
}

export function createPaymentRecord(csrf: string, businessId: string, vendorId: string, body: NewPaymentRecord, opts: Opts = {}) {
  const json = Object.fromEntries(Object.entries(body).filter(([, x]) => x !== undefined && x !== ""));
  return send<{ payment_record: PaymentRecord; duplicate_invoice_record_ids: string[] }>(csrf, "POST", `${vendorBase(businessId, vendorId)}/payment-records`, json, opts);
}

export const verifyPaymentRecord = (csrf: string, businessId: string, vendorId: string, id: string, opts: Opts = {}) =>
  send<PaymentRecord>(csrf, "POST", `${vendorBase(businessId, vendorId)}/payment-records/${encodeURIComponent(id)}/verify`, {}, opts);

export const vendorActivity = async (businessId: string, vendorId: string, opts: Opts = {}) =>
  (await get<{ events: ActivityEvent[] }>(`${vendorBase(businessId, vendorId)}/activity`, opts)).events;

export const verificationEvents = async (businessId: string, vendorId: string, opts: Opts = {}) =>
  (await get<{ events: VerificationEvent[] }>(`${vendorBase(businessId, vendorId)}/verification-events`, opts)).events;
