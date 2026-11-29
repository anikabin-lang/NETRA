/**
 * Optimistic route protection used by `src/proxy.ts`. It only checks whether
 * a session cookie is present. The backend validates the session on every API
 * call, and pages redirect to /login when `GET /auth/me` returns 401.
 */

/** Development cookie name, and the `__Host-` name used with HTTPS. */
export const SESSION_COOKIE_NAMES = ["netra_session", "__Host-netra_session"] as const;

export const PUBLIC_PATHS = ["/login", "/register"] as const;

export function isPublicPath(pathname: string): boolean {
  return PUBLIC_PATHS.some((p) => pathname === p || pathname.startsWith(`${p}/`));
}

export type RouteDecision = { action: "allow" } | { action: "redirect"; to: string };

export function routeDecision(pathname: string, hasSessionCookie: boolean): RouteDecision {
  if (isPublicPath(pathname)) return { action: "allow" };
  if (!hasSessionCookie) return { action: "redirect", to: "/login" };
  return { action: "allow" };
}
