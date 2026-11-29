"use client";

import { useEffect, useState } from "react";
import Link from "next/link";

import { Badge } from "@/components/ui/badge";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import type { BusinessContext, Finding, RiskAssessment } from "@/lib/api/advisory";
import { formatPaise, listVendors, type VendorListItem } from "@/lib/api/vendors";

const OUTCOME: Record<string, { text: string; variant: "destructive" | "secondary" | "outline" }> = {
  requires_verification: { text: "Requires verification", variant: "destructive" },
  no_discrepancy_found: { text: "No discrepancy found", variant: "secondary" },
  insufficient_context: { text: "Insufficient business context", variant: "outline" },
};

const SOURCE: Record<string, string> = {
  verified_record: "verified record",
  deterministic_rule: "rule",
  extraction: "extracted (unverified)",
  model: "model (advisory)",
};

const COMPARISON: Record<string, string> = {
  matches_active: "matches the approved method",
  differs: "DIFFERS from the approved method",
  matches_pending: "pending change (not approved)",
  matches_rejected: "previously REJECTED",
  matches_retired: "old/withdrawn details",
  last4_matches_active: "last 4 digits match; confirm full number",
  not_comparable: "nothing approved to compare with",
};

/** Optional vendor selector for message/evidence checks (lists real vendors only). */
export function VendorPicker({ businessId, value, onChange }: { businessId: string; value: string; onChange: (v: string) => void }) {
  const [vendors, setVendors] = useState<VendorListItem[]>([]);
  useEffect(() => {
    listVendors(businessId, { limit: 100 })
      .then((r) => setVendors(r.vendors))
      .catch(() => setVendors([]));
  }, [businessId]);
  return (
    <div className="grid gap-1.5">
      <Label htmlFor="claimed-vendor">Which vendor does this claim to come from? (optional)</Label>
      <select
        id="claimed-vendor"
        value={value}
        onChange={(e) => onChange(e.target.value)}
        className="border-input bg-background h-8 rounded-lg border px-2.5 text-sm"
      >
        <option value="">Let NETRA identify it from the sender and payment details</option>
        {vendors.map((v) => (
          <option key={v.id} value={v.id}>
            {v.display_name}
            {v.vendor_code ? ` (${v.vendor_code})` : ""}
          </option>
        ))}
      </select>
    </div>
  );
}

function FindingRow({ f }: { f: Finding }) {
  const tone = f.status === "consistent" ? "secondary" : f.severity === "high" ? "destructive" : "outline";
  return (
    <li className="grid gap-1 border-t py-2 first:border-t-0" data-testid="context-finding" data-code={f.code}>
      <div className="flex flex-wrap items-center gap-2">
        <Badge variant={tone}>{f.status.replaceAll("_", " ")}</Badge>
        <span className="font-medium">{f.code.replaceAll("_", " ")}</span>
        <Badge variant="ghost" className="text-muted-foreground">
          source: {SOURCE[f.source] ?? f.source}
        </Badge>
        {f.requires_human_verification && <Badge variant="outline">person must verify</Badge>}
      </div>
      <p>{f.explanation}</p>
      {f.evidence_ref && <p className="text-muted-foreground text-xs">Evidence: {f.evidence_ref}</p>}
    </li>
  );
}

export function BusinessContextCard({ ctx, businessId }: { ctx: BusinessContext; businessId: string }) {
  if (ctx.status === "not_available") {
    return (
      <Card>
        <CardHeader>
          <CardTitle as="h2">Business context</CardTitle>
        </CardHeader>
        <CardContent className="text-muted-foreground text-sm">Not available: {ctx.reason}.</CardContent>
      </Card>
    );
  }
  const o = OUTCOME[ctx.outcome];
  const recordFindings = ctx.findings.filter((f) => f.source !== "model");
  const modelFindings = ctx.findings.filter((f) => f.source === "model");
  return (
    <Card data-testid="business-context">
      <CardHeader>
        <CardTitle as="h2" className="flex flex-wrap items-center gap-2">
          Business context <Badge variant={o.variant} data-testid="context-outcome">{o.text}</Badge>
        </CardTitle>
        <CardDescription>
          Compared with records your team verified in NETRA. Deterministic rules, not a model, and not a fraud probability.
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-4 text-sm">
        <p className="font-medium" data-testid="context-summary">{ctx.summary}</p>

        <section className="grid gap-1">
          <h3 className="font-medium">Matched vendor</h3>
          {ctx.vendor ? (
            <p>
              <Link className="underline underline-offset-4" href={`/businesses/${businessId}/vendors/${ctx.vendor.id}`}>
                {ctx.vendor.display_name}
              </Link>{" "}
              <span className="text-muted-foreground">
                ({ctx.vendor.legal_name}) · matched by {ctx.vendor.match_basis.map((b) => b.replaceAll("_", " ")).join(", ")} · vendor{" "}
                {ctx.vendor.status}
              </span>
            </p>
          ) : ctx.candidate_vendors.length > 0 ? (
            <p>Several vendors match: {ctx.candidate_vendors.map((c) => c.display_name).join(", ")}. Select one and check again.</p>
          ) : (
            <p className="text-muted-foreground">No registered vendor identified.</p>
          )}
        </section>

        <section className="grid gap-1">
          <h3 className="font-medium">Sender verification</h3>
          <p>
            {ctx.sender ?? "No sender address"} → <Badge variant="outline">{ctx.sender_result.replaceAll("_", " ")}</Badge>
          </p>
        </section>

        {(ctx.active_payment_methods.length > 0 || ctx.proposed_payment_details.length > 0) && (
          <section className="grid gap-2">
            <h3 className="font-medium">Payment details: approved vs in this evidence</h3>
            <div className="grid gap-3 md:grid-cols-2">
              <div className="bg-muted/50 rounded-md p-2">
                <p className="text-muted-foreground mb-1 text-xs uppercase">Approved (verified record)</p>
                {ctx.active_payment_methods.length === 0 ? (
                  <p className="text-muted-foreground">No approved payment method on record.</p>
                ) : (
                  ctx.active_payment_methods.map((m) => (
                    <p key={m.id}>
                      {m.method_type === "upi" ? "UPI" : "Bank"} {m.display_masked} {m.ifsc ? `· ${m.ifsc}` : ""} · {m.beneficiary_name} (v{m.version})
                    </p>
                  ))
                )}
              </div>
              <div className="rounded-md border p-2">
                <p className="text-muted-foreground mb-1 text-xs uppercase">Found in evidence (unverified claim)</p>
                {ctx.proposed_payment_details.length === 0 ? (
                  <p className="text-muted-foreground">No payment details found.</p>
                ) : (
                  ctx.proposed_payment_details.map((p, i) => (
                    <p key={i} data-testid="proposed-detail">
                      {p.kind.replaceAll("_", " ")}: <span className="font-mono">{p.display}</span> —{" "}
                      <span className={p.comparison === "differs" || p.comparison === "matches_rejected" ? "text-destructive font-medium" : ""}>
                        {COMPARISON[p.comparison] ?? p.comparison}
                      </span>
                      {p.needs_manual_confirmation && (
                        <Badge variant="outline" className="ml-1">
                          confirm manually
                        </Badge>
                      )}
                    </p>
                  ))
                )}
              </div>
            </div>
          </section>
        )}

        {(ctx.invoice_references.length > 0 || ctx.amounts_minor.length > 0) && (
          <section className="grid gap-1">
            <h3 className="font-medium">Invoice comparison</h3>
            <p>
              {ctx.invoice_references.length > 0 && <>Invoice {ctx.invoice_references.join(", ")}. </>}
              {ctx.amounts_minor.length > 0 && <>Amount {ctx.amounts_minor.map((a) => formatPaise(a)).join(", ")}. </>}
              <span className="text-muted-foreground">{ctx.recorded_payment_count} recorded payment(s) for this vendor.</span>
            </p>
          </section>
        )}

        <section>
          <h3 className="font-medium">Findings</h3>
          <ul>{recordFindings.length === 0 ? <li className="text-muted-foreground">None.</li> : recordFindings.map((f, i) => <FindingRow key={i} f={f} />)}</ul>
        </section>

        {modelFindings.length > 0 && (
          <section className="bg-muted/40 rounded-md p-2">
            <h3 className="font-medium">Model context (advisory; not used for the outcome)</h3>
            <ul>{modelFindings.map((f, i) => <FindingRow key={i} f={f} />)}</ul>
          </section>
        )}

        {ctx.missing_information.length > 0 && (
          <section>
            <h3 className="font-medium">Missing information</h3>
            <ul className="text-muted-foreground list-disc pl-5">
              {ctx.missing_information.map((m) => (
                <li key={m}>{m}</li>
              ))}
            </ul>
          </section>
        )}
        <section>
          <h3 className="font-medium">Recommended next steps</h3>
          <ul className="list-disc pl-5" data-testid="next-steps">
            {ctx.recommended_next_steps.map((s) => (
              <li key={s}>{s}</li>
            ))}
          </ul>
        </section>
        <p className="text-muted-foreground text-xs">{ctx.basis}</p>
      </CardContent>
    </Card>
  );
}

export function AssessmentCard({ r }: { r: RiskAssessment }) {
  return (
    <Card>
      <CardHeader>
        <CardTitle as="h2">Overall advisory result</CardTitle>
        <CardDescription>From deterministic business-context rules only. NETRA never approves or blocks a payment.</CardDescription>
      </CardHeader>
      <CardContent className="grid gap-1 text-sm">
        {r.status === "rules_only" ? (
          <>
            <p>
              <Badge variant={OUTCOME[r.outcome].variant}>{OUTCOME[r.outcome].text}</Badge>
            </p>
            <p>{r.explanation}</p>
            <p className="text-muted-foreground text-xs">{r.note}</p>
          </>
        ) : (
          <p className="text-muted-foreground">Not computed: {r.reason}.</p>
        )}
      </CardContent>
    </Card>
  );
}
