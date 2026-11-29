/** Response types for the NETRA identity API (docs/API_SPECIFICATION.md). */

export type Role = "owner" | "admin" | "finance_operator" | "approver_auditor";

export const ROLE_LABELS: Record<Role, string> = {
  owner: "Owner",
  admin: "Administrator",
  finance_operator: "Finance operator",
  approver_auditor: "Approver / Auditor",
};

/** Roles that can be granted by invitation (owner is never invitable). */
export const INVITABLE_ROLES: Role[] = ["admin", "finance_operator", "approver_auditor"];

export const BUSINESS_TYPES = {
  private_limited: "Private limited company",
  public_limited: "Public limited company",
  llp: "LLP",
  partnership: "Partnership",
  sole_proprietorship: "Sole proprietorship",
  other: "Other",
} as const;
export type BusinessType = keyof typeof BUSINESS_TYPES;

export interface User {
  id: string;
  name: string;
  email: string;
  account_status: "active" | "locked" | "disabled";
  email_verified_at: string | null;
  last_login_at: string | null;
  created_at: string;
}

export interface Membership {
  business_id: string;
  business_name: string;
  business_type: BusinessType;
  role: Role;
  status: string;
  joined_at: string;
}

export interface Session {
  user: User;
  memberships: Membership[];
  csrf_token: string;
  session_expires_at: string;
}

export interface Business {
  id: string;
  business_name: string;
  business_type: BusinessType;
  created_at: string;
  role: Role;
}

export interface Member {
  membership_id: string;
  user_id: string;
  name: string;
  email: string;
  role: Role;
  status: string;
  joined_at: string;
}

export interface Invitation {
  id: string;
  email: string;
  role: Role;
  status: string;
  expires_at: string;
  created_at: string;
}

export interface InvitationCreated {
  invitation: Invitation;
  /** Present only in development (no email delivery yet). */
  development_token?: string;
}

/** Client-side mirror of the backend RBAC matrix (for showing/hiding UI only;
 * the backend enforces every permission). */
export function canManageMembers(role: Role): boolean {
  return role === "owner" || role === "admin";
}

/** Mirrors `rbac.rs` (ManageVendors). UI hint only; the backend enforces it. */
export function canManageVendors(role: Role): boolean {
  return role === "owner" || role === "admin" || role === "finance_operator";
}

/** Mirrors `rbac.rs` (VerifyVendorChanges). UI hint only; the backend enforces it. */
export function canVerifyVendorChanges(role: Role): boolean {
  return role === "owner" || role === "admin" || role === "approver_auditor";
}

/** Mirrors `rbac.rs` (RecordPayments). */
export function canRecordPayments(role: Role): boolean {
  return canManageVendors(role);
}
