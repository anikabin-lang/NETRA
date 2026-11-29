"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import Link from "next/link";
import { useParams } from "next/navigation";
import { ArrowLeft } from "lucide-react";

import { FormAlert, FormField } from "@/components/auth/form-field";
import { useSession } from "@/components/session-provider";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { ApiError } from "@/lib/api/client";
import { errorMessage, getBusiness } from "@/lib/api/identity";
import { canManageVendors, canRecordPayments, canVerifyVendorChanges, type Role } from "@/lib/api/types";
import {
  IDENTITY_METHODS,
  REQUEST_CHANNELS,
  addContact,
  addDomain,
  changeVendorStatus,
  completeOnboarding,
  createChangeRequest,
  createPaymentRecord,
  formatPaise,
  getVendor,
  label,
  listContacts,
  listDomains,
  listPaymentMethods,
  listPaymentRecords,
  listVendorChangeRequests,
  parseRupeesToPaise,
  setIdentityStatus,
  vendorActivity,
  verifyIdentity,
  verifyPaymentRecord,
  type ActivityEvent,
  type ChangeRequest,
  type Contact,
  type Domain,
  type PaymentMethod,
  type PaymentRecord,
  type Vendor,
} from "@/lib/api/vendors";

import { ChangeRequestCard } from "./change-request";
import { Empty, Select, StatusBadge, TextArea, when } from "./ui";

const TABS = [
  ["overview", "Overview"],
  ["contacts", "Contacts"],
  ["domains", "Verified domains"],
  ["methods", "Payment methods"],
  ["history-versions", "Method history"],
  ["changes", "Payment changes"],
  ["payments", "Payment history"],
  ["activity", "Activity"],
] as const;
type Tab = (typeof TABS)[number][0];

interface Data {
  vendor: Vendor;
  role: Role;
  contacts: Contact[];
  domains: Domain[];
  methods: PaymentMethod[];
  changes: ChangeRequest[];
  records: PaymentRecord[];
  provenance: string;
  activity: ActivityEvent[];
}

export function VendorDetail() {
  const { businessId, vendorId } = useParams<{ businessId: string; vendorId: string }>();
  const [tab, setTab] = useState<Tab>("overview");
  const [data, setData] = useState<Data | null>(null);
  const [state, setState] = useState<"loading" | "ready" | "not_found" | "error">("loading");
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const [b, vendor, contacts, domains, methods, changes, recs, activity] = await Promise.all([
        getBusiness(businessId),
        getVendor(businessId, vendorId),
        listContacts(businessId, vendorId),
        listDomains(businessId, vendorId),
        listPaymentMethods(businessId, vendorId),
        listVendorChangeRequests(businessId, vendorId, "all"),
        listPaymentRecords(businessId, vendorId, true),
        vendorActivity(businessId, vendorId),
      ]);
      setData({ vendor, role: b.role, contacts, domains, methods, changes, records: recs.payment_records, provenance: recs.provenance, activity });
      setState("ready");
    } catch (e) {
      if (e instanceof ApiError && (e.status === 404 || e.status === 400)) setState("not_found");
      else {
        setError(errorMessage(e));
        setState("error");
      }
    }
  }, [businessId, vendorId]);

  useEffect(() => {
    // Load from the backend when the vendor changes.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  const back = (
    <Link href={`/businesses/${businessId}/vendors`} className="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 text-sm">
      <ArrowLeft className="size-4" aria-hidden /> All vendors
    </Link>
  );
  if (state === "loading") return <p className="text-muted-foreground text-sm">Loading vendor…</p>;
  if (state === "not_found")
    return (
      <div className="mx-auto grid max-w-3xl gap-4">
        {back}
        <Card>
          <CardHeader>
            <CardTitle>Vendor not found</CardTitle>
            <CardDescription>It does not exist in this workspace.</CardDescription>
          </CardHeader>
        </Card>
      </div>
    );
  if (!data) return <FormAlert message={error} />;
  const { vendor, role } = data;
  const active = data.methods.filter((m) => m.status === "active");
  const open = data.changes.filter((c) => c.status === "verification_pending" || c.status === "awaiting_approval");

  return (
    <div className="mx-auto grid max-w-6xl gap-6">
      {back}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="font-heading text-2xl font-semibold tracking-tight" data-testid="vendor-name">
            {vendor.display_name}
          </h1>
          <p className="text-muted-foreground text-sm">
            {vendor.legal_name}
            {vendor.vendor_code ? ` · ${vendor.vendor_code}` : ""}
          </p>
        </div>
        <div className="flex flex-wrap gap-2">
          <StatusBadge status={vendor.status} testId="vendor-status" />
          <Badge variant={vendor.onboarding_status === "completed" ? "secondary" : "outline"}>
            Onboarding {vendor.onboarding_status}
          </Badge>
          {open.length > 0 && <Badge variant="outline">Payment change pending</Badge>}
        </div>
      </div>
      <nav className="flex flex-wrap gap-1 border-b pb-2" role="tablist" aria-label="Vendor sections">
        {TABS.map(([k, t]) => (
          <Button key={k} size="sm" role="tab" aria-selected={tab === k} variant={tab === k ? "default" : "ghost"} onClick={() => setTab(k)} data-testid={`tab-${k}`}>
            {t}
          </Button>
        ))}
      </nav>
      {tab === "overview" && <Overview d={data} businessId={businessId} onChanged={load} />}
      {tab === "contacts" && <Identities kind="contacts" d={data} businessId={businessId} onChanged={load} />}
      {tab === "domains" && <Identities kind="domains" d={data} businessId={businessId} onChanged={load} />}
      {tab === "methods" && (
        <Card>
          <CardHeader>
            <CardTitle>Current payment methods</CardTitle>
            <CardDescription>Only approved methods are listed here. Numbers are always masked; NETRA stores them encrypted.</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-2">
            {active.length === 0 ? <Empty>No approved payment method. Request one under “Payment changes”.</Empty> : active.map((m) => <MethodRow key={m.id} m={m} />)}
          </CardContent>
        </Card>
      )}
      {tab === "history-versions" && (
        <Card>
          <CardHeader>
            <CardTitle>Payment-method versions</CardTitle>
            <CardDescription>Every version is kept, including superseded, rejected and cancelled ones. Nothing is overwritten.</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-2" data-testid="method-history">
            {data.methods.length === 0 ? <Empty>No payment methods recorded.</Empty> : data.methods.map((m) => <MethodRow key={m.id} m={m} />)}
          </CardContent>
        </Card>
      )}
      {tab === "changes" && (
        <div className="grid gap-4">
          {canManageVendors(role) && vendor.status === "active" && open.length === 0 && (
            <NewChange businessId={businessId} vendorId={vendor.id} active={active} onChanged={load} />
          )}
          {open.length > 0 && <p className="text-muted-foreground text-sm">One payment change can be open at a time. Resolve it before requesting another.</p>}
          {data.changes.length === 0 ? (
            <Empty>No payment change requests.</Empty>
          ) : (
            data.changes.map((c) => <ChangeRequestCard key={c.id} businessId={businessId} cr={c} contacts={data.contacts} onChanged={load} />)
          )}
        </div>
      )}
      {tab === "payments" && <Payments d={data} businessId={businessId} onChanged={load} />}
      {tab === "activity" && (
        <Card>
          <CardHeader>
            <CardTitle>Activity</CardTitle>
            <CardDescription>Audit events for this vendor (never payment details).</CardDescription>
          </CardHeader>
          <CardContent>
            <ul className="grid gap-1 text-sm" data-testid="vendor-activity">
              {data.activity.map((a) => (
                <li key={a.id} className="flex flex-wrap gap-2 border-t py-1 first:border-t-0">
                  <span className="text-muted-foreground w-44 shrink-0">{when(a.created_at)}</span>
                  <span className="font-medium">{a.action.replace("vendor.", "").replaceAll("_", " ")}</span>
                  <span className="text-muted-foreground">by {a.actor_name ?? "unknown"}</span>
                </li>
              ))}
            </ul>
          </CardContent>
        </Card>
      )}
    </div>
  );
}

function MethodRow({ m }: { m: PaymentMethod }) {
  return (
    <div className="grid gap-1 rounded-md border p-3 text-sm md:grid-cols-[1fr_auto]" data-testid="method-row" data-status={m.status}>
      <div>
        <p className="font-mono">
          {m.method_type === "upi" ? "UPI " : "Bank "}
          {m.display_masked} {m.ifsc && <span className="font-sans">· IFSC {m.ifsc}</span>}
        </p>
        <p>
          {m.beneficiary_name}
          {m.bank_name ? ` · ${m.bank_name}` : ""} · version {m.version}
          {m.is_primary ? " · primary" : ""}
        </p>
        <p className="text-muted-foreground text-xs">
          Requested by {m.created_by_name} {when(m.created_at)}
          {m.verified_by_name && ` · verified by ${m.verified_by_name}`}
          {m.approved_by_name && ` · approved by ${m.approved_by_name} ${when(m.approved_at)}`}
          {m.superseded_at && ` · superseded ${when(m.superseded_at)}`}
          {m.status_reason && ` · ${m.status_reason}`}
        </p>
      </div>
      <StatusBadge status={m.status} />
    </div>
  );
}

function Overview({ d, businessId, onChanged }: { d: Data; businessId: string; onChanged: () => Promise<void> }) {
  const { session } = useSession();
  const v = d.vendor;
  const [error, setError] = useState<string | null>(null);
  const [reason, setReason] = useState("");
  const [method, setMethod] = useState("existing_contract");
  const [gstOk, setGstOk] = useState(false);
  const me = session.user.id;
  async function act(fn: () => Promise<unknown>) {
    setError(null);
    try {
      await fn();
      await onChanged();
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  const rows: [string, string | null][] = [
    ["Legal name", v.legal_name],
    ["Vendor code", v.vendor_code],
    ["GSTIN", v.gstin ? `${v.gstin} (${label(v.gstin_status)})` : null],
    ["General email", v.contact_email],
    ["General phone", v.contact_phone],
    ["Address", v.address],
    ["Registered by", `${v.created_by_name}, ${when(v.created_at)}`],
    ["Onboarding", v.onboarding_status === "completed" ? `completed by ${v.onboarded_by_name}, ${when(v.onboarded_at)}` : "pending a second person"],
    ["Status reason", v.status_reason],
  ];
  return (
    <div className="grid gap-4 lg:grid-cols-[2fr_1fr]">
      <Card>
        <CardHeader>
          <CardTitle>Vendor record</CardTitle>
          <CardDescription>GSTIN checks are format and check-digit only; NETRA has no official GSTIN verification integration.</CardDescription>
        </CardHeader>
        <CardContent>
          <dl className="grid gap-2 text-sm sm:grid-cols-[10rem_1fr]">
            {rows.map(([k, val]) => (
              <div key={k} className="contents">
                <dt className="text-muted-foreground">{k}</dt>
                <dd>{val ?? "—"}</dd>
              </div>
            ))}
          </dl>
        </CardContent>
      </Card>
      <Card>
        <CardHeader>
          <CardTitle>Actions</CardTitle>
        </CardHeader>
        <CardContent className="grid gap-3 text-sm">
          <FormAlert message={error} />
          {v.onboarding_status === "pending" && canVerifyVendorChanges(d.role) && v.created_by !== me && (
            <div className="grid gap-2" data-testid="onboarding-form">
              <Select id="onb-method" label="Complete onboarding: how did you verify the vendor?" value={method} onChange={(e) => setMethod(e.target.value)}>
                {IDENTITY_METHODS.map(([k, t]) => (
                  <option key={k} value={k}>
                    {t}
                  </option>
                ))}
              </Select>
              {v.gstin && (
                <label className="flex items-center gap-2">
                  <input type="checkbox" checked={gstOk} onChange={(e) => setGstOk(e.target.checked)} /> I checked the GSTIN against an official record myself
                </label>
              )}
              <Button size="sm" onClick={() => act(() => completeOnboarding(session.csrf_token, businessId, v.id, { method, gstin_internally_verified: gstOk, row_version: v.row_version }))}>
                Complete onboarding
              </Button>
            </div>
          )}
          {v.onboarding_status === "pending" && v.created_by === me && <p className="text-muted-foreground">You registered this vendor, so someone else must complete onboarding.</p>}
          <TextArea id="status-reason" label="Reason (required to suspend)" value={reason} onChange={(e) => setReason(e.target.value)} />
          <div className="flex flex-wrap gap-2">
            {v.status !== "suspended" && (
              <Button size="sm" variant="destructive" disabled={!reason.trim()} onClick={() => act(() => changeVendorStatus(session.csrf_token, businessId, v.id, { status: "suspended", reason, row_version: v.row_version }))}>
                Suspend
              </Button>
            )}
            {v.status === "active" && canManageVendors(d.role) && (
              <Button size="sm" variant="outline" onClick={() => act(() => changeVendorStatus(session.csrf_token, businessId, v.id, { status: "inactive", reason: reason || undefined, row_version: v.row_version }))}>
                Deactivate
              </Button>
            )}
            {v.status !== "active" && (
              <Button size="sm" variant="outline" onClick={() => act(() => changeVendorStatus(session.csrf_token, businessId, v.id, { status: "active", reason: reason || undefined, row_version: v.row_version }))}>
                Activate
              </Button>
            )}
          </div>
        </CardContent>
      </Card>
    </div>
  );
}

function Identities({ kind, d, businessId, onChanged }: { kind: "contacts" | "domains"; d: Data; businessId: string; onChanged: () => Promise<void> }) {
  const { session } = useSession();
  const me = session.user.id;
  const items: (Contact | Domain)[] = kind === "contacts" ? d.contacts : d.domains;
  const [error, setError] = useState<string | null>(null);
  const [form, setForm] = useState({ kind: "email", value: "", name: "", sub: false });
  const [method, setMethod] = useState<Record<string, string>>({});
  async function act(fn: () => Promise<unknown>) {
    setError(null);
    try {
      await fn();
      await onChanged();
    } catch (e) {
      setError(errorMessage(e));
    }
  }
  async function add(e: FormEvent) {
    e.preventDefault();
    await act(async () => {
      if (kind === "contacts") await addContact(session.csrf_token, businessId, d.vendor.id, { kind: form.kind, value: form.value, contact_name: form.name || undefined });
      else await addDomain(session.csrf_token, businessId, d.vendor.id, { domain: form.value, allow_subdomains: form.sub });
      setForm({ ...form, value: "", name: "" });
    });
  }
  return (
    <div className="grid gap-4 lg:grid-cols-[2fr_1fr]">
      <Card>
        <CardHeader>
          <CardTitle>{kind === "contacts" ? "Vendor contacts" : "Vendor email domains"}</CardTitle>
          <CardDescription>
            {kind === "contacts"
              ? "Verified contacts are the trusted channels for confirming payment changes. A display name is never proof of identity."
              : "Exact domain matching. A matching domain does not prove who sent an email: addresses can be spoofed and mailboxes compromised."}
          </CardDescription>
        </CardHeader>
        <CardContent className="grid gap-2">
          <FormAlert message={error} />
          {items.length === 0 && <Empty>Nothing registered yet.</Empty>}
          {items.map((it) => {
            const isContact = "kind" in it;
            const title = isContact ? `${(it as Contact).contact_name ? `${(it as Contact).contact_name} — ` : ""}${(it as Contact).value}` : (it as Domain).domain_unicode;
            const sub = isContact ? (it as Contact).kind : (it as Domain).allow_subdomains ? "subdomains allowed" : "exact domain only";
            const canVerify = canVerifyVendorChanges(d.role) && it.created_by !== me && ["unverified", "pending_verification", "expired"].includes(it.verification_status);
            return (
              <div key={it.id} className="grid gap-2 rounded-md border p-3 text-sm" data-testid={`${kind}-row`} data-status={it.verification_status}>
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <p className="font-medium">
                    {title} <span className="text-muted-foreground font-normal">· {sub}</span>
                  </p>
                  <StatusBadge status={it.verification_status} />
                </div>
                <p className="text-muted-foreground text-xs">
                  Added by {it.created_by_name} {when(it.created_at)}
                  {it.verified_by_name && ` · verified by ${it.verified_by_name} on ${when(it.verified_at)} (${label(it.verification_method)})`}
                </p>
                <div className="flex flex-wrap items-end gap-2">
                  {canVerify && (
                    <>
                      <select
                        aria-label="Verification method"
                        className="border-input bg-background h-8 rounded-lg border px-2 text-sm"
                        value={method[it.id] ?? "callback_known_number"}
                        onChange={(e) => setMethod({ ...method, [it.id]: e.target.value })}
                      >
                        {IDENTITY_METHODS.map(([k, t]) => (
                          <option key={k} value={k}>
                            {t}
                          </option>
                        ))}
                      </select>
                      <Button size="sm" variant="outline" data-testid="verify-identity" onClick={() => act(() => verifyIdentity(session.csrf_token, businessId, d.vendor.id, kind, it.id, { method: method[it.id] ?? "callback_known_number" }))}>
                        Record verification
                      </Button>
                    </>
                  )}
                  {(it.verification_status === "verified" || it.verification_status === "expired") && (
                    <Button
                      size="sm"
                      variant="ghost"
                      onClick={() => {
                        const reason = window.prompt("Why revoke this record?");
                        if (reason) void act(() => setIdentityStatus(session.csrf_token, businessId, d.vendor.id, kind, it.id, { status: "revoked", reason }));
                      }}
                    >
                      Revoke
                    </Button>
                  )}
                  {it.created_by === me && it.verification_status !== "verified" && <span className="text-muted-foreground text-xs">You added this; someone else must verify it.</span>}
                </div>
              </div>
            );
          })}
        </CardContent>
      </Card>
      {canManageVendors(d.role) && (
        <Card>
          <CardHeader>
            <CardTitle>{kind === "contacts" ? "Add contact" : "Add domain"}</CardTitle>
            <CardDescription>Added as unverified. Another authorised person records the independent verification.</CardDescription>
          </CardHeader>
          <CardContent>
            <form onSubmit={add} className="grid gap-3">
              {kind === "contacts" && (
                <>
                  <Select id="contact-kind" label="Type" value={form.kind} onChange={(e) => setForm({ ...form, kind: e.target.value })}>
                    <option value="email">Email</option>
                    <option value="phone">Phone</option>
                  </Select>
                  <FormField id="contact-name" label="Contact name" value={form.name} onChange={(e) => setForm({ ...form, name: e.target.value })} />
                </>
              )}
              <FormField
                id="identity-value"
                label={kind === "contacts" ? (form.kind === "email" ? "Email address" : "Phone number") : "Domain"}
                placeholder={kind === "domains" ? "supplier.example" : undefined}
                value={form.value}
                onChange={(e) => setForm({ ...form, value: e.target.value })}
              />
              {kind === "domains" && (
                <label className="flex items-center gap-2 text-sm">
                  <input type="checkbox" checked={form.sub} onChange={(e) => setForm({ ...form, sub: e.target.checked })} /> Also trust its subdomains
                </label>
              )}
              <Button type="submit" disabled={!form.value.trim()} data-testid="add-identity">
                Add
              </Button>
            </form>
          </CardContent>
        </Card>
      )}
    </div>
  );
}

function NewChange({ businessId, vendorId, active, onChanged }: { businessId: string; vendorId: string; active: PaymentMethod[]; onChanged: () => Promise<void> }) {
  const { session } = useSession();
  const [f, setF] = useState({
    previous: active[0]?.id ?? "",
    method_type: (active[0]?.method_type ?? "bank_account") as "bank_account" | "upi",
    beneficiary_name: "",
    bank_name: "",
    ifsc: "",
    account_number: "",
    upi_id: "",
    reason: "",
    request_channel: "email",
    evidence_sha256: "",
  });
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await createChangeRequest(session.csrf_token, businessId, vendorId, {
        change_type: f.previous ? "replace_payment_method" : "add_payment_method",
        previous_payment_method_id: f.previous || undefined,
        method_type: f.method_type,
        beneficiary_name: f.beneficiary_name,
        bank_name: f.method_type === "bank_account" ? f.bank_name : undefined,
        ifsc: f.method_type === "bank_account" ? f.ifsc : undefined,
        account_number: f.method_type === "bank_account" ? f.account_number : undefined,
        upi_id: f.method_type === "upi" ? f.upi_id : undefined,
        reason: f.reason,
        request_channel: f.request_channel,
        evidence_sha256: f.evidence_sha256 || undefined,
      });
      await onChanged();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }
  const set = (k: keyof typeof f) => (e: { target: { value: string } }) => setF({ ...f, [k]: e.target.value });
  return (
    <Card data-testid="new-change-form">
      <CardHeader>
        <CardTitle>Request a payment-detail change</CardTitle>
        <CardDescription>
          The new details are stored encrypted and stay <strong>pending</strong>. The current approved method remains active until another
          person verifies the change through a contact already on file and a third person approves it.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={submit} className="grid gap-4">
          <div className="grid gap-4 md:grid-cols-2">
            <Select id="cr-previous" label="Change" value={f.previous} onChange={set("previous")}>
              <option value="">Add a new payment method</option>
              {active.map((m) => (
                <option key={m.id} value={m.id}>
                  Replace {m.display_masked} (v{m.version})
                </option>
              ))}
            </Select>
            <Select id="cr-type" label="Method type" value={f.method_type} onChange={set("method_type")} disabled={!!f.previous}>
              <option value="bank_account">Bank account</option>
              <option value="upi">UPI</option>
            </Select>
            <FormField id="cr-beneficiary" label="Beneficiary name" value={f.beneficiary_name} onChange={set("beneficiary_name")} />
            {f.method_type === "bank_account" ? (
              <>
                <FormField id="cr-account" label="Account number" autoComplete="off" value={f.account_number} onChange={set("account_number")} hint="Encrypted on save; shown masked afterwards" />
                <FormField id="cr-ifsc" label="IFSC" value={f.ifsc} onChange={set("ifsc")} />
                <FormField id="cr-bank" label="Bank name (optional)" value={f.bank_name} onChange={set("bank_name")} />
              </>
            ) : (
              <FormField id="cr-upi" label="UPI ID" autoComplete="off" value={f.upi_id} onChange={set("upi_id")} />
            )}
            <Select id="cr-channel" label="How did the request arrive?" value={f.request_channel} onChange={set("request_channel")}>
              {REQUEST_CHANNELS.map(([k, t]) => (
                <option key={k} value={k}>
                  {t}
                </option>
              ))}
            </Select>
            <FormField id="cr-evidence" label="Evidence SHA-256 (optional)" value={f.evidence_sha256} onChange={set("evidence_sha256")} hint="From Message check → Upload evidence" />
          </div>
          <TextArea id="cr-reason-new" label="Reason for the change" value={f.reason} onChange={set("reason")} />
          <FormAlert message={error} />
          <Button type="submit" disabled={busy || f.reason.trim().length < 5 || f.beneficiary_name.trim().length < 2} data-testid="new-change-submit">
            {busy ? "Submitting…" : "Submit for verification"}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}

function Payments({ d, businessId, onChanged }: { d: Data; businessId: string; onChanged: () => Promise<void> }) {
  const { session } = useSession();
  const me = session.user.id;
  const usable = d.methods.filter((m) => m.status === "active" || m.status === "superseded");
  const [f, setF] = useState({ amount: "", paid_on: "", invoice_reference: "", payment_method_id: "", transaction_reference: "", payment_status: "completed" });
  const [dup, setDup] = useState(false);
  const [error, setError] = useState<string | null>(null);
  async function submit(e: FormEvent) {
    e.preventDefault();
    setError(null);
    const paise = parseRupeesToPaise(f.amount);
    if (paise === null) {
      setError("Enter an amount in rupees, e.g. 12,500.00");
      return;
    }
    try {
      await createPaymentRecord(session.csrf_token, businessId, d.vendor.id, {
        amount_minor: paise,
        paid_on: f.paid_on,
        invoice_reference: f.invoice_reference || undefined,
        payment_method_id: f.payment_method_id || undefined,
        transaction_reference: f.transaction_reference || undefined,
        payment_status: f.payment_status,
        confirm_duplicate_invoice: dup || undefined,
      });
      setF({ ...f, amount: "", invoice_reference: "", transaction_reference: "" });
      setDup(false);
      await onChanged();
    } catch (err) {
      setError(errorMessage(err));
    }
  }
  const set = (k: keyof typeof f) => (e: { target: { value: string } }) => setF({ ...f, [k]: e.target.value });
  return (
    <div className="grid gap-4 lg:grid-cols-[2fr_1fr]">
      <Card>
        <CardHeader>
          <CardTitle>Payment history</CardTitle>
          <CardDescription>{d.provenance}</CardDescription>
        </CardHeader>
        <CardContent>
          {d.records.length === 0 ? (
            <Empty>No payments recorded. NETRA needs at least 5 recorded payments before it compares invoice amounts.</Empty>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-sm" data-testid="payment-records">
                <thead>
                  <tr className="text-muted-foreground text-left text-xs">
                    <th className="py-1">Paid on</th>
                    <th>Amount</th>
                    <th>Invoice</th>
                    <th>Method</th>
                    <th>Txn ref</th>
                    <th>Record</th>
                  </tr>
                </thead>
                <tbody>
                  {d.records.map((r) => (
                    <tr key={r.id} className={`border-t ${r.record_status !== "current" ? "text-muted-foreground line-through" : ""}`}>
                      <td className="py-1">{r.paid_on}</td>
                      <td className="tabular-nums">{formatPaise(r.amount_minor, r.currency)}</td>
                      <td>{r.invoice_reference ?? "—"}</td>
                      <td className="font-mono text-xs">{r.payment_method_display ? `${r.payment_method_display} v${r.payment_method_version}` : "—"}</td>
                      <td className="font-mono text-xs">{r.transaction_reference_masked ?? "—"}</td>
                      <td className="no-underline">
                        <StatusBadge status={r.record_status === "current" ? r.verification_status : r.record_status} />
                        {r.record_status === "current" && r.verification_status === "unverified" && canVerifyVendorChanges(d.role) && r.created_by !== me && (
                          <Button size="xs" variant="ghost" onClick={() => verifyPaymentRecord(session.csrf_token, businessId, d.vendor.id, r.id).then(onChanged, (e) => setError(errorMessage(e)))}>
                            Verify
                          </Button>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </CardContent>
      </Card>
      {canRecordPayments(d.role) && (
        <Card>
          <CardHeader>
            <CardTitle>Record a payment</CardTitle>
            <CardDescription>Payments you already made, from your own records. Stored as unverified until a second person checks them.</CardDescription>
          </CardHeader>
          <CardContent>
            <form onSubmit={submit} className="grid gap-3" data-testid="payment-form">
              <FormField id="pay-amount" label="Amount (₹)" inputMode="decimal" value={f.amount} onChange={set("amount")} />
              <FormField id="pay-date" label="Paid on" type="date" value={f.paid_on} onChange={set("paid_on")} />
              <FormField id="pay-invoice" label="Invoice reference" value={f.invoice_reference} onChange={set("invoice_reference")} />
              <Select id="pay-method" label="Paid to" value={f.payment_method_id} onChange={set("payment_method_id")}>
                <option value="">Not recorded</option>
                {usable.map((m) => (
                  <option key={m.id} value={m.id}>
                    {m.display_masked} (v{m.version}, {label(m.status)})
                  </option>
                ))}
              </Select>
              <FormField id="pay-ref" label="Transaction reference (stored masked)" value={f.transaction_reference} onChange={set("transaction_reference")} />
              <Select id="pay-status" label="Status" value={f.payment_status} onChange={set("payment_status")}>
                <option value="completed">Completed</option>
                <option value="failed">Failed</option>
                <option value="reversed">Reversed</option>
                <option value="unknown">Unknown</option>
              </Select>
              {error?.includes("same invoice reference") && (
                <label className="flex items-center gap-2 text-sm">
                  <input type="checkbox" checked={dup} onChange={(e) => setDup(e.target.checked)} /> I checked; this is not a duplicate payment
                </label>
              )}
              <FormAlert message={error} />
              <Button type="submit" disabled={!f.amount || !f.paid_on}>
                Record payment
              </Button>
            </form>
          </CardContent>
        </Card>
      )}
    </div>
  );
}
