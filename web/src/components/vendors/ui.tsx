"use client";

import type { ComponentProps, ReactNode } from "react";

import { Badge } from "@/components/ui/badge";
import { Label } from "@/components/ui/label";
import { label } from "@/lib/api/vendors";

const GOOD = new Set(["verified", "active", "approved", "completed", "internally_verified"]);
const BAD = new Set(["rejected", "revoked", "suspended", "expired"]);

/** Status badge with plain-language text (verified ≠ checked by a bank). */
export function StatusBadge({ status, testId }: { status: string | null | undefined; testId?: string }) {
  const s = status ?? "";
  const variant = GOOD.has(s) ? "secondary" : BAD.has(s) ? "destructive" : "outline";
  return (
    <Badge variant={variant} data-testid={testId} data-status={s}>
      {label(s)}
    </Badge>
  );
}

export function Select({ id, label: text, children, ...rest }: { id: string; label: string; children: ReactNode } & ComponentProps<"select">) {
  return (
    <div className="grid gap-1.5">
      <Label htmlFor={id}>{text}</Label>
      <select id={id} className="border-input bg-background h-8 rounded-lg border px-2.5 text-sm" {...rest}>
        {children}
      </select>
    </div>
  );
}

export function TextArea({ id, label: text, ...rest }: { id: string; label: string } & ComponentProps<"textarea">) {
  return (
    <div className="grid gap-1.5">
      <Label htmlFor={id}>{text}</Label>
      <textarea id={id} rows={2} className="border-input bg-background rounded-md border px-3 py-2 text-sm" {...rest} />
    </div>
  );
}

export const when = (iso: string | null | undefined) =>
  iso ? new Date(iso).toLocaleString("en-IN", { dateStyle: "medium", timeStyle: "short" }) : "—";

export function Empty({ children }: { children: ReactNode }) {
  return <p className="text-muted-foreground rounded-md border border-dashed p-4 text-center text-sm">{children}</p>;
}
