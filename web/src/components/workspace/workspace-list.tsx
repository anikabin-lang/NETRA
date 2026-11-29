"use client";

import { useState, type FormEvent } from "react";
import Link from "next/link";
import { ChevronRight } from "lucide-react";

import { FormAlert, FormField } from "@/components/auth/form-field";
import { useSession } from "@/components/session-provider";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { acceptInvitation, createBusiness, errorMessage } from "@/lib/api/identity";
import { BUSINESS_TYPES, ROLE_LABELS, type BusinessType } from "@/lib/api/types";

export function WorkspaceList() {
  const { session } = useSession();
  const memberships = session.memberships;

  return (
    <Card>
      <CardHeader>
        <CardTitle>Your workspaces</CardTitle>
        <CardDescription>Businesses you belong to. Each workspace&apos;s data is isolated from the others.</CardDescription>
      </CardHeader>
      <CardContent>
        {memberships.length === 0 ? (
          <p className="text-muted-foreground text-sm" data-testid="no-workspaces">
            You are not a member of any business yet. Create one below, or join with an invitation code.
          </p>
        ) : (
          <ul className="divide-y" data-testid="workspace-list">
            {memberships.map((m) => (
              <li key={m.business_id}>
                <Link
                  href={`/businesses/${m.business_id}`}
                  className="hover:bg-muted/50 -mx-2 flex items-center justify-between gap-3 rounded-md px-2 py-3"
                >
                  <div className="min-w-0">
                    <p className="truncate font-medium">{m.business_name}</p>
                    <p className="text-muted-foreground text-xs">{BUSINESS_TYPES[m.business_type] ?? m.business_type}</p>
                  </div>
                  <div className="flex items-center gap-2">
                    <Badge variant="secondary">{ROLE_LABELS[m.role] ?? m.role}</Badge>
                    <ChevronRight className="text-muted-foreground size-4" aria-hidden />
                  </div>
                </Link>
              </li>
            ))}
          </ul>
        )}
      </CardContent>
    </Card>
  );
}

export function CreateWorkspaceForm() {
  const { session, refresh } = useSession();
  const [name, setName] = useState("");
  const [type, setType] = useState<BusinessType>("private_limited");
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  async function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (name.trim().length < 2) return setError("Business name must be 2 to 200 characters.");
    setPending(true);
    setError(null);
    try {
      await createBusiness(session.csrf_token, name.trim(), type);
      setName("");
      await refresh();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setPending(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Create a workspace</CardTitle>
        <CardDescription>You become its owner.</CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={onSubmit} className="space-y-3" noValidate>
          <FormAlert message={error} />
          <FormField id="new-business-name" label="Business name" value={name} onChange={(e) => setName(e.target.value)} />
          <div className="space-y-1.5">
            <Label htmlFor="new-business-type">Business type</Label>
            <select
              id="new-business-type"
              className="border-input bg-background h-8 w-full rounded-lg border px-2.5 text-sm"
              value={type}
              onChange={(e) => setType(e.target.value as BusinessType)}
            >
              {Object.entries(BUSINESS_TYPES).map(([value, label]) => (
                <option key={value} value={value}>
                  {label}
                </option>
              ))}
            </select>
          </div>
          <Button type="submit" disabled={pending}>
            {pending ? "Creating…" : "Create workspace"}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}

export function JoinWorkspaceForm() {
  const { session, refresh } = useSession();
  const [code, setCode] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [joined, setJoined] = useState<string | null>(null);
  const [pending, setPending] = useState(false);

  async function onSubmit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setPending(true);
    setError(null);
    setJoined(null);
    try {
      const membership = await acceptInvitation(session.csrf_token, code.trim());
      setJoined(`You joined ${membership.business_name} as ${ROLE_LABELS[membership.role]}.`);
      setCode("");
      await refresh();
    } catch (e) {
      setError(errorMessage(e) === "Resource not found" ? "This invitation code is invalid, expired or for another email." : errorMessage(e));
    } finally {
      setPending(false);
    }
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle>Join with an invitation</CardTitle>
        <CardDescription>Paste the invitation code you received. It only works for {session.user.email}.</CardDescription>
      </CardHeader>
      <CardContent>
        <form onSubmit={onSubmit} className="space-y-3" noValidate>
          <FormAlert message={error} />
          {joined && (
            <p className="text-sm text-green-700 dark:text-green-400" role="status">
              {joined}
            </p>
          )}
          <FormField
            id="invitation-code"
            label="Invitation code"
            autoComplete="off"
            spellCheck={false}
            value={code}
            onChange={(e) => setCode(e.target.value)}
          />
          <Button type="submit" variant="outline" disabled={pending || code.trim().length === 0}>
            {pending ? "Joining…" : "Join workspace"}
          </Button>
        </form>
      </CardContent>
    </Card>
  );
}
