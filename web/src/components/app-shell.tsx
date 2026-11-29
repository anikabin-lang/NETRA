"use client";

import type { ReactNode } from "react";
import Link from "next/link";
import { usePathname } from "next/navigation";
import {
  AlertTriangle,
  BadgeCheck,
  Building2,
  CreditCard,
  MailSearch,
  FileSearch,
  LayoutDashboard,
  LogOut,
  Network,
  ScrollText,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";

import { useSession } from "@/components/session-provider";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";

const PLANNED = [
  { label: "Evidence", icon: FileSearch },
  { label: "Risk assessments", icon: ShieldAlert },
  { label: "Threat graph", icon: Network },
  { label: "Payments", icon: CreditCard },
  { label: "Incidents", icon: AlertTriangle },
  { label: "Audit log", icon: ScrollText },
] as const;

/** Application frame: sidebar navigation, signed-in user and sign-out. */
export function AppShell({ children }: { children: ReactNode }) {
  const { session, logout } = useSession();
  const pathname = usePathname();
  const onDashboard = pathname === "/";
  // Workspace-scoped destinations appear once a workspace is open.
  const businessId = /^\/businesses\/([^/]+)/.exec(pathname)?.[1];
  const live = businessId
    ? [
        { href: `/businesses/${businessId}/vendors`, label: "Vendors", icon: Building2, match: `/businesses/${businessId}/vendors` },
        { href: `/businesses/${businessId}/approvals`, label: "Change approvals", icon: BadgeCheck, match: `/businesses/${businessId}/approvals` },
        { href: `/businesses/${businessId}/check`, label: "Message check", icon: MailSearch, match: `/businesses/${businessId}/check` },
      ]
    : [];

  return (
    <div className="bg-background text-foreground flex min-h-svh flex-col md:flex-row">
      <aside className="bg-sidebar text-sidebar-foreground border-sidebar-border w-full shrink-0 border-b md:w-64 md:border-r md:border-b-0">
        <Link href="/" className="flex items-center gap-2 px-5 py-4">
          <ShieldCheck className="text-primary size-6" aria-hidden />
          <div>
            <p className="font-heading text-lg leading-none font-semibold tracking-tight">NETRA</p>
            <p className="text-muted-foreground text-xs">Financial scam prevention</p>
          </div>
        </Link>
        <Separator />
        <nav aria-label="Main" className="flex gap-1 overflow-x-auto p-3 md:flex-col">
          <Link
            href="/"
            aria-current={onDashboard ? "page" : undefined}
            className={
              onDashboard
                ? "bg-sidebar-accent text-sidebar-accent-foreground flex items-center gap-2 rounded-md px-3 py-2 text-sm font-medium whitespace-nowrap"
                : "hover:bg-sidebar-accent flex items-center gap-2 rounded-md px-3 py-2 text-sm whitespace-nowrap"
            }
          >
            <LayoutDashboard className="size-4" aria-hidden />
            Workspaces
          </Link>
          {live.map(({ href, label, icon: Icon, match }) => {
            const current = pathname.startsWith(match);
            return (
              <Link
                key={href}
                href={href}
                aria-current={current ? "page" : undefined}
                data-testid={`nav-${label.toLowerCase().replaceAll(" ", "-")}`}
                className={
                  current
                    ? "bg-sidebar-accent text-sidebar-accent-foreground flex items-center gap-2 rounded-md px-3 py-2 text-sm font-medium whitespace-nowrap"
                    : "hover:bg-sidebar-accent flex items-center gap-2 rounded-md px-3 py-2 text-sm whitespace-nowrap"
                }
              >
                <Icon className="size-4" aria-hidden />
                {label}
              </Link>
            );
          })}
          {!businessId && (
            <span className="text-muted-foreground flex items-center gap-2 rounded-md px-3 py-2 text-sm whitespace-nowrap">
              <Building2 className="size-4" aria-hidden />
              Vendors
              <Badge variant="outline" className="ml-auto">
                Open a workspace
              </Badge>
            </span>
          )}
          {PLANNED.map(({ label, icon: Icon }) => (
            <span
              key={label}
              aria-disabled
              className="text-muted-foreground flex items-center gap-2 rounded-md px-3 py-2 text-sm whitespace-nowrap"
            >
              <Icon className="size-4" aria-hidden />
              {label}
              <Badge variant="outline" className="ml-auto">
                Planned
              </Badge>
            </span>
          ))}
        </nav>
      </aside>
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex h-14 items-center justify-between gap-4 border-b px-6">
          <Badge variant="secondary">Prototype</Badge>
          <div className="flex min-w-0 items-center gap-3">
            <div className="min-w-0 text-right">
              <p className="truncate text-sm font-medium" data-testid="current-user-name">
                {session.user.name}
              </p>
              <p className="text-muted-foreground truncate text-xs">{session.user.email}</p>
            </div>
            <Button variant="outline" size="sm" onClick={() => void logout()}>
              <LogOut aria-hidden />
              Sign out
            </Button>
          </div>
        </header>
        <main className="flex-1 p-6">{children}</main>
      </div>
    </div>
  );
}
