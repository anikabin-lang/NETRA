"use client";

import { useState, type FormEvent } from "react";

import { FormAlert, FormField } from "@/components/auth/form-field";
import { useSession } from "@/components/session-provider";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { errorMessage } from "@/lib/api/identity";
import {
  CHANGE_METHODS,
  approveChangeRequest,
  cancelChangeRequest,
  label,
  rejectChangeRequest,
  verifyChangeRequest,
  type ChangeRequest,
  type Contact,
  type PaymentMethod,
} from "@/lib/api/vendors";

import { Select, StatusBadge, TextArea, when } from "./ui";

function MethodBox({ title, m, tone }: { title: string; m: PaymentMethod | null; tone: "current" | "proposed" }) {
  return (
    <div className={tone === "current" ? "bg-muted/50 rounded-md p-3" : "rounded-md border border-dashed p-3"} data-testid={`cr-${tone}`}>
      <p className="text-muted-foreground mb-1 text-xs uppercase">{title}</p>
      {m ? (
        <div className="grid gap-0.5 text-sm">
          <p className="font-mono" data-testid={`cr-${tone}-masked`}>
            {m.method_type === "upi" ? "UPI " : ""}
            {m.display_masked}
          </p>
          {m.ifsc && <p>IFSC {m.ifsc}</p>}
          <p>{m.beneficiary_name}</p>
          {m.bank_name && <p className="text-muted-foreground">{m.bank_name}</p>}
          <p>
            Version {m.version} · <StatusBadge status={m.status} />
          </p>
        </div>
      ) : (
        <p className="text-muted-foreground text-sm">None. This adds a new payment method.</p>
      )}
    </div>
  );
}

/**
 * One payment-detail change request with the maker-checker actions the viewer may take. The server
 * re-checks every rule (requester ≠ verifier ≠ approver, trusted channel, read-back match, versions).
 */
export function ChangeRequestCard({
  businessId,
  cr,
  contacts,
  onChanged,
  showVendor = false,
}: {
  businessId: string;
  cr: ChangeRequest;
  contacts: Contact[] | null;
  onChanged: () => Promise<void> | void;
  showVendor?: boolean;
}) {
  const { session } = useSession();
  const [panel, setPanel] = useState<"none" | "verify" | "approve" | "reject" | "cancel">("none");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [form, setForm] = useState({ method: "callback_known_number", contact: "", confirmed: "", notes: "", reason: "" });

  // Only contacts verified BEFORE the request can verify it (the server enforces this too).
  const trusted = (contacts ?? []).filter((c) => c.verification_status === "verified" && c.verified_at && Date.parse(c.verified_at) < Date.parse(cr.requested_at));
  const isUpi = cr.proposed?.method_type === "upi";

  async function run(e: FormEvent, action: () => Promise<unknown>) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      await action();
      setPanel("none");
      await onChanged();
    } catch (err) {
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }

  const v = cr.viewer;
  return (
    <Card data-testid="change-request" data-status={cr.status}>
      <CardHeader>
        <CardTitle className="flex flex-wrap items-center gap-2 text-base">
          {showVendor && <span>{cr.vendor_display_name}:</span>}
          {cr.change_type === "replace_payment_method" ? "Replace payment method" : "Add payment method"}
          <StatusBadge status={cr.status} testId="cr-status" />
        </CardTitle>
        <CardDescription>
          Requested by {cr.requested_by_name} on {when(cr.requested_at)} via {label(cr.request_channel)} · expires {when(cr.expires_at)}
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3 text-sm">
        <div className="grid gap-3 md:grid-cols-2">
          <MethodBox title="Currently approved (stays active until approval)" m={cr.previous} tone="current" />
          <MethodBox title="Proposed (pending, cannot be used)" m={cr.proposed} tone="proposed" />
        </div>
        <p>
          <span className="font-medium">Reason:</span> {cr.reason}
        </p>
        {cr.evidence_sha256 && <p className="text-muted-foreground break-all text-xs">Evidence SHA-256 {cr.evidence_sha256}</p>}
        {cr.warnings && cr.warnings.length > 0 && (
          <div className="border-destructive/30 bg-destructive/10 text-destructive rounded-md border p-2" role="alert">
            {cr.warnings.map((w) => (
              <p key={w}>
                {w === "matches_previously_rejected_details"
                  ? "These details were REJECTED before for this vendor."
                  : w === "beneficiary_active_for_another_vendor"
                    ? "These details are the approved account of a DIFFERENT vendor."
                    : w}
              </p>
            ))}
          </div>
        )}
        <ol className="grid gap-1" data-testid="cr-trail">
          <li>
            1. Requested — {cr.requested_by_name}, {when(cr.requested_at)}
          </li>
          <li>
            2. Independent verification —{" "}
            {cr.verified_by_name ? (
              <>
                {cr.verified_by_name}, {when(cr.verified_at)} via {label(cr.verification_method)} with {cr.verification_contact_label}
                {cr.details_confirmed && <Badge variant="secondary" className="ml-1">details read back and matched</Badge>}
              </>
            ) : (
              <span className="text-muted-foreground">not yet recorded</span>
            )}
          </li>
          <li>
            3. Decision —{" "}
            {cr.decided_by_name ? (
              <>
                {label(cr.status)} by {cr.decided_by_name}, {when(cr.decided_at)}
                {cr.decision_reason ? `: ${cr.decision_reason}` : ""}
              </>
            ) : (
              <span className="text-muted-foreground">pending</span>
            )}
          </li>
        </ol>
        <p className="text-muted-foreground text-xs">{cr.disclaimer}</p>
        {v.note && (
          <p className="text-muted-foreground" data-testid="cr-viewer-note">
            {v.note}
          </p>
        )}
        <div className="flex flex-wrap gap-2">
          {v.can_verify && (
            <Button size="sm" variant="outline" onClick={() => setPanel("verify")} data-testid="cr-verify-open">
              Record verification
            </Button>
          )}
          {v.can_approve && (
            <Button size="sm" onClick={() => setPanel("approve")} data-testid="cr-approve-open">
              Approve
            </Button>
          )}
          {v.can_reject && (
            <Button size="sm" variant="destructive" onClick={() => setPanel("reject")} data-testid="cr-reject-open">
              Reject
            </Button>
          )}
          {v.can_cancel && (
            <Button size="sm" variant="ghost" onClick={() => setPanel("cancel")}>
              Cancel request
            </Button>
          )}
        </div>
        <FormAlert message={error} />

        {panel === "verify" && (
          <form
            className="bg-muted/30 grid gap-3 rounded-md border p-3"
            data-testid="cr-verify-form"
            onSubmit={(e) =>
              run(e, () =>
                verifyChangeRequest(session.csrf_token, businessId, cr.id, {
                  method: form.method,
                  trusted_contact_id: form.contact,
                  ...(isUpi ? { confirmed_upi_id: form.confirmed } : { confirmed_account_number: form.confirmed }),
                  notes: form.notes || undefined,
                  row_version: cr.row_version,
                }),
              )
            }
          >
            <p>
              Contact the vendor through a channel that was <strong>already verified before this request</strong>, never one given in the
              request itself. Ask them to read back the full {isUpi ? "UPI ID" : "account number"}.
            </p>
            <Select id="cr-method" label="How did you confirm it?" value={form.method} onChange={(e) => setForm({ ...form, method: e.target.value })}>
              {CHANGE_METHODS.map(([k, t]) => (
                <option key={k} value={k}>
                  {t}
                </option>
              ))}
            </Select>
            <Select id="cr-contact" label="Trusted contact used" value={form.contact} onChange={(e) => setForm({ ...form, contact: e.target.value })} required>
              <option value="">Choose a verified contact…</option>
              {trusted.map((c) => (
                <option key={c.id} value={c.id}>
                  {c.contact_name ? `${c.contact_name} — ` : ""}
                  {c.value} ({c.kind})
                </option>
              ))}
            </Select>
            {trusted.length === 0 && <p className="text-destructive">No contact of this vendor was verified before this request. Verify a contact first.</p>}
            <FormField
              id="cr-confirmed"
              label={isUpi ? "UPI ID as read back by the vendor" : "Account number as read back by the vendor"}
              value={form.confirmed}
              autoComplete="off"
              onChange={(e) => setForm({ ...form, confirmed: e.target.value })}
              hint="Compared with the stored (encrypted) proposal. Not saved."
            />
            <TextArea id="cr-notes" label="Notes (optional)" value={form.notes} onChange={(e) => setForm({ ...form, notes: e.target.value })} />
            <Button type="submit" disabled={busy || !form.contact || !form.confirmed.trim()}>
              {busy ? "Checking…" : "Record verification"}
            </Button>
          </form>
        )}
        {panel === "approve" && (
          <form
            className="bg-muted/30 grid gap-3 rounded-md border p-3"
            data-testid="cr-approve-form"
            onSubmit={(e) => run(e, () => approveChangeRequest(session.csrf_token, businessId, cr.id, { row_version: cr.row_version, note: form.notes || undefined }))}
          >
            <p>
              Approving activates the proposed method and moves the current one to history, in one step. It records that your business
              verified the change; it does <strong>not</strong> mean a bank confirmed the account.
            </p>
            <TextArea id="cr-approve-note" label="Note (optional)" value={form.notes} onChange={(e) => setForm({ ...form, notes: e.target.value })} />
            <Button type="submit" disabled={busy}>
              {busy ? "Approving…" : "Approve change"}
            </Button>
          </form>
        )}
        {(panel === "reject" || panel === "cancel") && (
          <form
            className="bg-muted/30 grid gap-3 rounded-md border p-3"
            onSubmit={(e) =>
              run(e, () =>
                (panel === "reject" ? rejectChangeRequest : cancelChangeRequest)(session.csrf_token, businessId, cr.id, {
                  reason: form.reason,
                  row_version: cr.row_version,
                }),
              )
            }
          >
            <TextArea id="cr-reason" label={panel === "reject" ? "Why is this change rejected?" : "Why cancel?"} value={form.reason} onChange={(e) => setForm({ ...form, reason: e.target.value })} />
            <p className="text-muted-foreground">The current approved method is not affected.</p>
            <Button type="submit" variant={panel === "reject" ? "destructive" : "outline"} disabled={busy || !form.reason.trim()}>
              {panel === "reject" ? "Reject change" : "Cancel request"}
            </Button>
          </form>
        )}
      </CardContent>
    </Card>
  );
}
