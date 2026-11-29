"use client";

import { useRouter } from "next/navigation";
import { createContext, useCallback, useContext, useEffect, useState, type ReactNode } from "react";

import { errorMessage, getSession, logout as apiLogout } from "@/lib/api/identity";
import type { Session } from "@/lib/api/types";

interface SessionContextValue {
  session: Session;
  /** Reload `/auth/me` (e.g. after creating or joining a business). */
  refresh: () => Promise<void>;
  logout: () => Promise<void>;
}

const SessionContext = createContext<SessionContextValue | null>(null);

export function useSession(): SessionContextValue {
  const value = useContext(SessionContext);
  if (!value) throw new Error("useSession must be used inside <SessionProvider>");
  return value;
}

/**
 * Loads the current session from the backend (through the same-origin proxy)
 * and redirects to /login when there is none. The session token stays in its
 * HttpOnly cookie; only the CSRF token is held in memory.
 */
export function SessionProvider({ children }: { children: ReactNode }) {
  const router = useRouter();
  const [session, setSession] = useState<Session | null>(null);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async () => {
    try {
      const current = await getSession();
      if (!current) {
        router.replace("/login");
        return;
      }
      setSession(current);
      setError(null);
    } catch (e) {
      setError(errorMessage(e));
    }
  }, [router]);

  useEffect(() => {
    // Initial load from an external system (the backend) on mount.
    // eslint-disable-next-line react-hooks/set-state-in-effect
    void load();
  }, [load]);

  const logout = useCallback(async () => {
    if (session) {
      try {
        await apiLogout(session.csrf_token);
      } catch {
        // Even if the request fails, leave the app; the cookie expires on its own.
      }
    }
    setSession(null);
    router.replace("/login");
    router.refresh();
  }, [router, session]);

  if (error) {
    return (
      <div className="flex min-h-svh items-center justify-center p-6" role="alert">
        <div className="max-w-sm space-y-3 text-center">
          <p className="font-medium">Could not load your session</p>
          <p className="text-muted-foreground text-sm">{error}</p>
          <button className="text-sm underline" onClick={() => void load()}>
            Try again
          </button>
        </div>
      </div>
    );
  }

  if (!session) {
    return (
      <div className="text-muted-foreground flex min-h-svh items-center justify-center text-sm" aria-busy="true">
        Loading your workspace…
      </div>
    );
  }

  return <SessionContext.Provider value={{ session, refresh: load, logout }}>{children}</SessionContext.Provider>;
}
