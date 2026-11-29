import type { ReactNode } from "react";

import { AppShell } from "@/components/app-shell";
import { SessionProvider } from "@/components/session-provider";

/** Signed-in area. `src/proxy.ts` redirects visitors without a session cookie;
 * `SessionProvider` validates the session with the backend. */
export default function AppLayout({ children }: { children: ReactNode }) {
  return (
    <SessionProvider>
      <AppShell>{children}</AppShell>
    </SessionProvider>
  );
}
