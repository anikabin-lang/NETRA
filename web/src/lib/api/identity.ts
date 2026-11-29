/**
 * Identity API calls. The session lives only in the HttpOnly cookie, which the
 * browser sends automatically to the same-origin `/netra-api` proxy. Nothing
 * here reads or stores the session token. The CSRF token comes from the
 * session response and is kept in memory only.
 */
import { ApiError, apiFetch, type ApiFetchOptions } from "./client";
import type {
  Business,
  BusinessType,
  InvitationCreated,
  Member,
  Membership,
  Role,
  Session,
} from "./types";

type Opts = Pick<ApiFetchOptions, "baseUrl" | "fetchImpl">;

export interface RegisterInput {
  name: string;
  email: string;
  password: string;
  business?: { business_name: string; business_type: BusinessType };
}

export async function register(input: RegisterInput, opts: Opts = {}): Promise<Session> {
  return (await apiFetch<Session>("api/v1/auth/register", { ...opts, method: "POST", json: input })).data;
}

export async function login(email: string, password: string, opts: Opts = {}): Promise<Session> {
  return (await apiFetch<Session>("api/v1/auth/login", { ...opts, method: "POST", json: { email, password } }))
    .data;
}

/** Current session, or `null` when not signed in (401). */
export async function getSession(opts: Opts = {}): Promise<Session | null> {
  try {
    return (await apiFetch<Session>("api/v1/auth/me", opts)).data;
  } catch (error) {
    if (error instanceof ApiError && error.status === 401) return null;
    throw error;
  }
}

export async function logout(csrfToken: string, opts: Opts = {}): Promise<void> {
  await apiFetch<null>("api/v1/auth/logout", { ...opts, method: "POST", csrfToken });
}

export async function createBusiness(
  csrfToken: string,
  business_name: string,
  business_type: BusinessType,
  opts: Opts = {},
): Promise<Business> {
  return (
    await apiFetch<Business>("api/v1/businesses", {
      ...opts,
      method: "POST",
      csrfToken,
      json: { business_name, business_type },
    })
  ).data;
}

export async function getBusiness(businessId: string, opts: Opts = {}): Promise<Business> {
  return (await apiFetch<Business>(`api/v1/businesses/${encodeURIComponent(businessId)}`, opts)).data;
}

export async function listMembers(businessId: string, opts: Opts = {}): Promise<Member[]> {
  const { data } = await apiFetch<{ members: Member[] }>(
    `api/v1/businesses/${encodeURIComponent(businessId)}/members`,
    opts,
  );
  return data.members;
}

export async function createInvitation(
  csrfToken: string,
  businessId: string,
  email: string,
  role: Role,
  opts: Opts = {},
): Promise<InvitationCreated> {
  return (
    await apiFetch<InvitationCreated>(`api/v1/businesses/${encodeURIComponent(businessId)}/invitations`, {
      ...opts,
      method: "POST",
      csrfToken,
      json: { email, role },
    })
  ).data;
}

export async function acceptInvitation(csrfToken: string, token: string, opts: Opts = {}): Promise<Membership> {
  return (
    await apiFetch<Membership>("api/v1/invitations/accept", {
      ...opts,
      method: "POST",
      csrfToken,
      json: { token },
    })
  ).data;
}

/** User-facing message for an API failure. */
export function errorMessage(error: unknown): string {
  if (error instanceof ApiError) {
    if (error.status === 0) return "Cannot reach NETRA. Check that the backend is running.";
    if (error.status === 429) return "Too many attempts. Please wait a moment and try again.";
    return error.message;
  }
  return "Something went wrong. Please try again.";
}

/** Field errors from a 422 response, keyed by field name. */
export function fieldErrors(error: unknown): Record<string, string> {
  if (!(error instanceof ApiError) || !error.problem?.errors) return {};
  return Object.fromEntries(error.problem.errors.map((e) => [e.field, e.message]));
}
