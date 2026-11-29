//! **businesses**: tenant workspaces, memberships, invitations, and the
//! authorization gate that sets the per-request tenant (RLS) context.
//!
//! Owns `businesses`, `business_memberships` and `invitations`.

pub mod access;
pub mod routes;
pub mod service;

pub use access::{BusinessScope, authorize};
