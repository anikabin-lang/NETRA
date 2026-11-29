"use client";

import { useCallback, useEffect, useState } from "react";
import Link from "next/link";
import { useParams } from "next/navigation";
import { ArrowLeft } from "lucide-react";

import { FormAlert } from "@/components/auth/form-field";
import { Button } from "@/components/ui/button";
import { Card, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { errorMessage } from "@/lib/api/identity";
import { listChangeRequests, listContacts, type ChangeRequest, type Contact } from "@/lib/api/vendors";

import { ChangeRequestCard } from "./change-request";
import { Empty } from "./ui";

/** Business-wide inbox of payment-detail changes waiting for verification or approval. */
export function ApprovalInbox() {
  const { businessId } = useParams<{ businessId: string }>();
  const [filter, setFilter] = useState<"open" | "closed">("open");
  const [items, setItems] = useState<ChangeRequest[] | null>(null);
  const [contacts, setContacts] = useState<Record<string, Contact[]>>({});
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const list = await listChangeRequests(businessId, filter);
      const vendorIds = [...new Set(list.map((c) => c.vendor_id))];
      const entries = await Promise.all(vendorIds.map(async (v) => [v, await listContacts(businessId, v)] as const));
      setContacts(Object.fromEntries(entries));
      setItems(list);
      setError(null);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [businessId, filter]);

  useEffect(() => {
    // Reload from the backend when the filter changes.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  return (
    <div className="mx-auto grid max-w-5xl gap-6">
      <Link href={`/businesses/${businessId}/vendors`} className="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 text-sm">
        <ArrowLeft className="size-4" aria-hidden /> Vendor Intelligence
      </Link>
      <Card>
        <CardHeader>
          <CardTitle as="h1">Payment change approvals</CardTitle>
          <CardDescription>
            Every new or changed payment method needs three different people: the requester, a verifier who confirms the change through a
            contact already verified in NETRA, and an approver. Approval records your team&apos;s verification. It is not a bank&apos;s
            confirmation that the account belongs to the vendor.
          </CardDescription>
        </CardHeader>
      </Card>
      <div className="flex flex-wrap gap-2" role="tablist" aria-label="Request status">
        <Button size="sm" variant={filter === "open" ? "default" : "outline"} onClick={() => setFilter("open")} role="tab" aria-selected={filter === "open"}>
          Open
        </Button>
        <Button size="sm" variant={filter === "closed" ? "default" : "outline"} onClick={() => setFilter("closed")} role="tab" aria-selected={filter === "closed"}>
          Closed
        </Button>
      </div>
      <FormAlert message={error} />
      {items === null ? (
        <p className="text-muted-foreground text-sm">Loading…</p>
      ) : items.length === 0 ? (
        <Empty>{filter === "open" ? "No payment changes are waiting." : "No closed payment changes."}</Empty>
      ) : (
        <div className="grid gap-4" data-testid="approval-inbox">
          {items.map((c) => (
            <ChangeRequestCard key={c.id} businessId={businessId} cr={c} contacts={contacts[c.vendor_id] ?? null} onChanged={load} showVendor />
          ))}
        </div>
      )}
    </div>
  );
}
