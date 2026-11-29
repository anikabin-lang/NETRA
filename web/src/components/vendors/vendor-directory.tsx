"use client";

import { useCallback, useEffect, useState, type FormEvent } from "react";
import Link from "next/link";
import { useParams, useRouter } from "next/navigation";
import { ArrowLeft, Plus } from "lucide-react";

import { FormAlert, FormField } from "@/components/auth/form-field";
import { useSession } from "@/components/session-provider";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { ApiError } from "@/lib/api/client";
import { errorMessage, getBusiness } from "@/lib/api/identity";
import { canManageVendors, type Role } from "@/lib/api/types";
import { createVendor, listVendors, vendorSummary, type VendorListItem, type VendorSummary } from "@/lib/api/vendors";

import { Empty, Select, StatusBadge } from "./ui";

export function VendorDirectory() {
  const { businessId } = useParams<{ businessId: string }>();
  const [role, setRole] = useState<Role | null>(null);
  const [summary, setSummary] = useState<VendorSummary | null>(null);
  const [rows, setRows] = useState<VendorListItem[] | null>(null);
  const [total, setTotal] = useState(0);
  const [q, setQ] = useState("");
  const [status, setStatus] = useState("");
  const [verification, setVerification] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  const load = useCallback(async () => {
    try {
      const [b, s, list] = await Promise.all([
        getBusiness(businessId),
        vendorSummary(businessId),
        listVendors(businessId, { q, status, verification, limit: 100 }),
      ]);
      setRole(b.role);
      setSummary(s);
      setRows(list.vendors);
      setTotal(list.total);
      setError(null);
    } catch (e) {
      setError(e instanceof ApiError && e.status === 404 ? "Workspace not found." : errorMessage(e));
    }
  }, [businessId, q, status, verification]);

  useEffect(() => {
    // Reload from the backend when the filters change.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  const tiles: [string, number | undefined, string][] = [
    ["Total vendors", summary?.total_vendors, "tile-total"],
    ["Active", summary?.active_vendors, "tile-active"],
    ["Pending onboarding", summary?.pending_onboarding, "tile-onboarding"],
    ["Suspended", summary?.suspended_vendors, "tile-suspended"],
    ["Pending payment changes", summary?.pending_payment_changes, "tile-pending-changes"],
    ["Need verification", summary?.vendors_needing_verification, "tile-needs-verification"],
  ];

  return (
    <div className="mx-auto grid max-w-6xl gap-6">
      <Link href={`/businesses/${businessId}`} className="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 text-sm">
        <ArrowLeft className="size-4" aria-hidden /> Back to workspace
      </Link>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="font-heading text-2xl font-semibold tracking-tight">Vendor Intelligence</h1>
          <p className="text-muted-foreground text-sm">
            Verified supplier records that NETRA compares incoming messages and invoices against.
          </p>
        </div>
        <div className="flex gap-2">
          <Link href={`/businesses/${businessId}/approvals`} className="text-sm font-medium underline underline-offset-4" data-testid="approvals-link">
            Change approvals
            {summary && summary.pending_payment_changes > 0 && <Badge className="ml-1">{summary.pending_payment_changes}</Badge>}
          </Link>
          {role && canManageVendors(role) && (
            <Button size="sm" onClick={() => setAdding((a) => !a)} data-testid="add-vendor-toggle">
              <Plus aria-hidden /> Add vendor
            </Button>
          )}
        </div>
      </div>
      <FormAlert message={error} />

      <div className="grid grid-cols-2 gap-3 md:grid-cols-3 lg:grid-cols-6" role="group" aria-label="Vendor counts">
        {tiles.map(([text, value, id]) => (
          <Card key={id} size="sm">
            <CardContent>
              <p className="text-muted-foreground text-xs">{text}</p>
              <p className="text-2xl font-semibold tabular-nums" data-testid={id}>
                {value ?? "–"}
              </p>
            </CardContent>
          </Card>
        ))}
      </div>

      {adding && <AddVendor businessId={businessId} onClose={() => setAdding(false)} />}

      <Card>
        <CardHeader>
          <CardTitle>Vendor directory</CardTitle>
          <CardDescription>{total} vendor(s) match the filters.</CardDescription>
        </CardHeader>
        <CardContent className="grid gap-4">
          <div className="grid gap-3 md:grid-cols-[2fr_1fr_1fr]">
            <div className="grid gap-1.5">
              <label htmlFor="vendor-search" className="text-sm font-medium">
                Search
              </label>
              <Input id="vendor-search" placeholder="Name, vendor code or GSTIN" value={q} onChange={(e) => setQ(e.target.value)} />
            </div>
            <Select id="vendor-status" label="Status" value={status} onChange={(e) => setStatus(e.target.value)}>
              <option value="">Any</option>
              <option value="active">Active</option>
              <option value="inactive">Inactive</option>
              <option value="suspended">Suspended</option>
            </Select>
            <Select id="vendor-verification" label="Verification" value={verification} onChange={(e) => setVerification(e.target.value)}>
              <option value="">Any</option>
              <option value="needs_verification">Needs verification</option>
              <option value="verified">Fully verified</option>
            </Select>
          </div>
          {rows === null ? (
            <p className="text-muted-foreground text-sm">Loading vendors…</p>
          ) : rows.length === 0 ? (
            <Empty>
              {q || status || verification
                ? "No vendors match these filters."
                : "No vendors yet. Add your suppliers, then verify their email domains, contacts and payment details."}
            </Empty>
          ) : (
            <div className="overflow-x-auto">
              <table className="w-full text-sm" data-testid="vendor-table">
                <thead>
                  <tr className="text-muted-foreground text-left text-xs">
                    <th className="py-2">Vendor</th>
                    <th>Status</th>
                    <th>Verified domains</th>
                    <th>Payment method</th>
                    <th>Changes</th>
                    <th>Verification</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((v) => (
                    <tr key={v.id} className="border-t" data-testid="vendor-row">
                      <td className="py-2">
                        <Link href={`/businesses/${businessId}/vendors/${v.id}`} className="font-medium underline-offset-4 hover:underline">
                          {v.display_name}
                        </Link>
                        <p className="text-muted-foreground text-xs">
                          {v.legal_name}
                          {v.vendor_code ? ` · ${v.vendor_code}` : ""}
                        </p>
                      </td>
                      <td>
                        <StatusBadge status={v.status} />
                      </td>
                      <td className="text-xs">{v.verified_domains.length ? v.verified_domains.join(", ") : <span className="text-muted-foreground">none</span>}</td>
                      <td className="text-xs">{v.active_payment_methods > 0 ? `${v.active_payment_methods} approved` : <span className="text-muted-foreground">none approved</span>}</td>
                      <td>{v.pending_payment_change ? <Badge variant="outline">change pending</Badge> : <span className="text-muted-foreground text-xs">—</span>}</td>
                      <td>{v.needs_verification ? <Badge variant="outline">needs verification</Badge> : <Badge variant="secondary">verified records</Badge>}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </CardContent>
      </Card>
    </div>
  );
}

function AddVendor({ businessId, onClose }: { businessId: string; onClose: () => void }) {
  const { session } = useSession();
  const router = useRouter();
  const [f, setF] = useState({ legal_name: "", display_name: "", vendor_code: "", gstin: "", contact_email: "", contact_phone: "", address: "" });
  const [confirm, setConfirm] = useState(false);
  const [needConfirm, setNeedConfirm] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const v = await createVendor(session.csrf_token, businessId, { ...f, confirm_not_duplicate: confirm || undefined });
      router.push(`/businesses/${businessId}/vendors/${v.id}`);
    } catch (err) {
      if (err instanceof ApiError && err.status === 409 && err.message.includes("same legal name")) setNeedConfirm(true);
      setError(errorMessage(err));
    } finally {
      setBusy(false);
    }
  }
  const field = (k: keyof typeof f, text: string, hint?: string) => (
    <FormField id={`new-${k}`} label={text} hint={hint} value={f[k]} onChange={(e) => setF({ ...f, [k]: e.target.value })} />
  );
  return (
    <Card data-testid="add-vendor-form">
      <CardHeader>
        <CardTitle>Register a vendor</CardTitle>
        <CardDescription>
          Add only suppliers you actually work with. NETRA never creates vendors from incoming emails or invoices. A second authorised person
          completes onboarding.
        </CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={submit} className="grid gap-4" noValidate>
          <div className="grid gap-4 md:grid-cols-2">
            {field("legal_name", "Legal name *")}
            {field("display_name", "Display name")}
            {field("vendor_code", "Vendor code", "Your internal supplier code")}
            {field("gstin", "GSTIN", "Format and check digit are validated; this is not an official verification")}
            {field("contact_email", "General contact email")}
            {field("contact_phone", "General contact phone")}
          </div>
          {field("address", "Address")}
          {needConfirm && (
            <label className="flex items-center gap-2 text-sm">
              <input type="checkbox" checked={confirm} onChange={(e) => setConfirm(e.target.checked)} data-testid="confirm-not-duplicate" />
              I checked: this is a different supplier from the existing vendor with the same name.
            </label>
          )}
          <FormAlert message={error} />
          <div className="flex gap-2">
            <Button type="submit" disabled={busy || f.legal_name.trim().length < 2} data-testid="add-vendor-submit">
              {busy ? "Saving…" : "Register vendor"}
            </Button>
            <Button type="button" variant="ghost" onClick={onClose}>
              Cancel
            </Button>
          </div>
        </form>
      </CardContent>
    </Card>
  );
}
