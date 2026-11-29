import { NextResponse, type NextRequest } from "next/server";

import { SESSION_COOKIE_NAMES, routeDecision } from "@/lib/auth/routes";

/**
 * Optimistic check only: redirect visitors without a session cookie to /login.
 * No database or API call happens here. The backend authorises every API
 * request, and pages handle an invalid session (401) by redirecting.
 */
export function proxy(request: NextRequest) {
  const hasCookie = SESSION_COOKIE_NAMES.some((name) => request.cookies.has(name));
  const decision = routeDecision(request.nextUrl.pathname, hasCookie);
  if (decision.action === "redirect") {
    return NextResponse.redirect(new URL(decision.to, request.url));
  }
  return NextResponse.next();
}

export const config = {
  // Skip the API proxy, Next.js internals and static files.
  matcher: ["/((?!netra-api|_next/static|_next/image|favicon.ico|.*\\.(?:svg|png|jpg|jpeg|gif|webp|ico)$).*)"],
};
