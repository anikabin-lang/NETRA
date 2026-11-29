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
import { Label } from "@/components/ui/label";
import { ApiError } from "@/lib/api/client";
import { createInvitation, errorMessage, getBusiness, listMembers } from "@/lib/api/identity";
import {
  BUSINESS_TYPES,
  INVITABLE_ROLES,
  ROLE_LABELS,
  canManageMembers,
  type Business,
  type Member,
  type Role,
} from "@/lib/api/types";

type Load =
  | { state: "loading" }
  | { state: "not_found" }
  | { state: "error"; message: string }
  | { state: "ready"; business: Business; members: Member[] | null };

export function WorkspaceDetails() {
  const { businessId } = useParams<{ businessId: string }>();
  const [load, setLoad] = useState<Load>({ state: "loading" });

  const fetchAll = useCallback(async () => {
    try {
      const business = await getBusiness(businessId);
      // Members are only listed for roles allowed to see them; the backend enforces this too.
      const members = canManageMembers(business.role) ? await listMembers(businessId) : null;
      setLoad({ state: "ready", business, members });
    } catch (e) {
      if (e instanceof ApiError && (e.status === 404 || e.status === 400)) setLoad({ state: "not_found" });
      else setLoad({ state: "error", message: errorMessage(e) });
    }
  }, [businessId]);

  useEffect(() => {
    // Load from the backend when the workspace ID changes.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void fetchAll();
  }, [fetchAll]);

  const back = (
    <Link href="/" className="text-muted-foreground hover:text-foreground inline-flex items-center gap-1 text-sm">
      <ArrowLeft className="size-4" aria-hidden /> All workspaces
    </Link>
  );

  if (load.state === "loading") return <p className="text-muted-foreground text-sm">Loading workspace…</p>;
  if (load.state === "not_found")
    return (
      <div className="mx-auto max-w-3xl space-y-4">
        {back}
        <Card>
          <CardHeader>
            <CardTitle>Workspace not found</CardTitle>
            <CardDescription>It does not exist, or you are not a member of it.</CardDescription>
          </CardHeader>
        </Card>
      </div>
    );
  if (load.state === "error")
    return (
      <div className="mx-auto max-w-3xl space-y-4">
        {back}
        <FormAlert message={load.message} />
      </div>
    );

  const { business, members } = load;
  return (
    <div className="mx-auto max-w-5xl space-y-6">
      {back}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h1 className="font-heading text-2xl font-semibold tracking-tight" data-testid="business-name">
            {business.business_name}
          </h1>
          <p className="text-muted-foreground text-sm">{BUSINESS_TYPES[business.business_type] ?? business.business_type}</p>
        </div>
        <div className="flex items-center gap-2">
          <Link href={`/businesses/${business.id}/vendors`} className="text-sm font-medium underline underline-offset-4" data-testid="vendors-link">
            Vendor Intelligence
          </Link>
          <Link href={`/businesses/${business.id}/check`} className="text-sm font-medium underline underline-offset-4" data-testid="message-check-link">
            Message check (model advisory)
          </Link>
          <Badge data-testid="my-role">{ROLE_LABELS[business.role]}</Badge>
        </div>
      </div>

      {members ? (
        <div className="grid gap-6 lg:grid-cols-[2fr_1fr]">
          <MembersCard members={members} />
          <InviteCard businessId={business.id} onInvited={fetchAll} />
        </div>
      ) : (
        <Card>
          <CardHeader>
            <CardTitle>Team</CardTitle>
            <CardDescription>
              Your role ({ROLE_LABELS[business.role]}) does not include managing members. Ask an owner or
              administrator.
            </CardDescription>
          </CardHeader>
        </Card>
      )}
    </div>
  );
}

function MembersCard({ members }: { members: Member[] }) {
  return (
    <Card>
      <CardHeader>
        <CardTitle>Members</CardTitle>
        <CardDescription>{members.length} people in this workspace</CardDescription>
      </CardHeader>
      <CardContent>
        <ul className="divide-y" data-testid="member-list">
          {members.map((m) => (
            <li key={m.membership_id} className="flex items-center justify-between gap-3 py-2.5">
              <div className="min-w-0">
                <p className="truncate text-sm font-medium">{m.name}</p>
                <p className="text-muted-foreground truncate text-xs">{m.email}</p>
              </div>
              <Badge variant="secondary">{ROLE_LABELS[m.role] ?? m.role}</Badge>
            </li>
          ))}
        </ul>
      </CardContent>
    </Card>
  );
}

function InviteCard({ businessId, onInvited }: { businessId: string; onInvited: () => Promise<void> }) {
  const { session } = useSession();
  const [email, setEmail] = useState("");
  const [role, setRole] = useState<Role>("finance_operator");
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<{ email: string; token?: string } | null>(null);
  const [pending, setPending] = useState(false);

  async function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setPending(true);
    setError(null);
    setResult(null);
    try {
      const created = await createInvitation(session.csrf_token, businessId, email.trim(), role);
      setResult({ email: created.invitation.email, token: created.development_token });
      setEmail("");
      await onInvited();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setPending(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Invite a teammate</CardTitle>
        <CardDescription>Invitations expire after 7 days. Email delivery is not set up yet.</CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={onSubmit} className="space-y-3" noValidate>
          <FormAlert message={error} />
          <FormField id="invite-email" label="Email" type="email" value={email} onChange={(e) => setEmail(e.target.value)} />
          <div className="space-y-1.5">
            <Label htmlFor="invite-role">Role</Label>
            <select
              id="invite-role"
              className="border-input bg-background h-8 w-full rounded-lg border px-2.5 text-sm"
              value={role}
              onChange={(e) => setRole(e.target.value as Role)}
            >
              {INVITABLE_ROLES.map((r) => (
                <option key={r} value={r}>
                  {ROLE_LABELS[r]}
                </option>
              ))}
            </select>
          </div>
          <Button type="submit" disabled={pending || !email.trim()}>
            {pending ? "Inviting…" : "Create invitation"}
          </Button>
          {result && (
            <div className="bg-muted space-y-1 rounded-md p-3 text-xs" role="status" data-testid="invitation-result">
              <p>Invitation created for {result.email}.</p>
              {result.token && (
                <>
                  <p className="text-muted-foreground">Development only: share this code with them to join.</p>
                  <code className="block break-all select-all" data-testid="invitation-code">
                    {result.token}
                  </code>
                </>
              )}
            </div>
          )}
        </form>
      </CardContent>
    </Card>
  );
}
