//! Role-based access control: the single source of truth for what each role may do.
//!
//! The matrix mirrors docs/PRODUCT_REQUIREMENTS.md §8 (approved). Handlers never
//! check roles directly. They call `businesses::access::authorize` with a
//! [`Permission`], which looks up the caller's membership and consults [`allows`].

use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Owner,
    Admin,
    FinanceOperator,
    ApproverAuditor,
}

impl Role {
    pub const ALL: [Role; 4] = [
        Role::Owner,
        Role::Admin,
        Role::FinanceOperator,
        Role::ApproverAuditor,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Role::Owner => "owner",
            Role::Admin => "admin",
            Role::FinanceOperator => "finance_operator",
            Role::ApproverAuditor => "approver_auditor",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == raw)
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Capabilities from the approved permission matrix. Only some are used by
/// Day 2 endpoints; the rest are defined now so later modules cannot invent
/// conflicting rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    /// See the workspace itself (any active member).
    ViewBusiness,
    /// Manage business settings, delete workspace.
    ManageBusinessSettings,
    /// List members (API spec: owner, admin).
    ViewMembers,
    /// Invite/remove users, change roles.
    ManageMembers,
    /// Create/edit vendors, request payment-detail changes.
    ManageVendors,
    /// Verify/approve vendor change requests.
    VerifyVendorChanges,
    /// Upload evidence, run analysis.
    UploadEvidence,
    /// Record a payment for review.
    RecordPayments,
    /// Approve/reject payment review.
    ApprovePayments,
    /// Create/manage incidents.
    ManageIncidents,
    /// View and comment on incidents.
    CommentOnIncidents,
    /// View audit logs.
    ViewAuditLogs,
    /// Configure risk rules / approval policies.
    ConfigureRiskRules,
}

/// The permission matrix (docs/PRODUCT_REQUIREMENTS.md §8).
pub fn allows(role: Role, permission: Permission) -> bool {
    use Permission::*;
    use Role::*;
    match permission {
        ViewBusiness | UploadEvidence | CommentOnIncidents => true,
        ManageBusinessSettings => role == Owner,
        ViewMembers | ManageMembers | ConfigureRiskRules => matches!(role, Owner | Admin),
        ManageVendors | RecordPayments | ManageIncidents => {
            matches!(role, Owner | Admin | FinanceOperator)
        }
        VerifyVendorChanges | ApprovePayments | ViewAuditLogs => {
            matches!(role, Owner | Admin | ApproverAuditor)
        }
    }
}

/// Whether `actor` may grant `target` to someone by invitation (or role change).
///
/// `owner` is never assignable this way: ownership comes only from creating a
/// business (ownership transfer is a future, separately reviewed feature).
/// Admins manage non-owner roles; the matrix says "admin (not owner)".
pub fn can_assign_role(actor: Role, target: Role) -> bool {
    allows(actor, Permission::ManageMembers) && target != Role::Owner
}

#[cfg(test)]
mod tests {
    use super::*;
    use Permission::*;
    use Role::*;

    /// Expected matrix, written out independently of `allows` so a change to
    /// either one fails this test.
    const EXPECTED: &[(Permission, [bool; 4])] = &[
        //                        owner  admin  finop  appr
        (ViewBusiness, [true, true, true, true]),
        (ManageBusinessSettings, [true, false, false, false]),
        (ViewMembers, [true, true, false, false]),
        (ManageMembers, [true, true, false, false]),
        (ManageVendors, [true, true, true, false]),
        (VerifyVendorChanges, [true, true, false, true]),
        (UploadEvidence, [true, true, true, true]),
        (RecordPayments, [true, true, true, false]),
        (ApprovePayments, [true, true, false, true]),
        (ManageIncidents, [true, true, true, false]),
        (CommentOnIncidents, [true, true, true, true]),
        (ViewAuditLogs, [true, true, false, true]),
        (ConfigureRiskRules, [true, true, false, false]),
    ];

    #[test]
    fn matrix_matches_product_requirements() {
        for (permission, row) in EXPECTED {
            for (role, expected) in Role::ALL.iter().zip(row) {
                assert_eq!(
                    allows(*role, *permission),
                    *expected,
                    "{role} / {permission:?}"
                );
            }
        }
    }

    #[test]
    fn owner_role_cannot_be_assigned_and_only_managers_assign() {
        for actor in Role::ALL {
            assert!(!can_assign_role(actor, Owner));
        }
        assert!(can_assign_role(Owner, Admin));
        assert!(can_assign_role(Admin, Admin));
        assert!(can_assign_role(Admin, FinanceOperator));
        assert!(!can_assign_role(FinanceOperator, FinanceOperator));
        assert!(!can_assign_role(ApproverAuditor, ApproverAuditor));
    }

    #[test]
    fn role_round_trips_through_text() {
        for role in Role::ALL {
            assert_eq!(Role::parse(role.as_str()), Some(role));
        }
        assert_eq!(Role::parse("superadmin"), None);
        assert_eq!(Role::parse("Owner"), None);
    }
}
