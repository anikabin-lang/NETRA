//! Product module boundaries of the NETRA modular monolith (ADR-0001).
//!
//! Each module owns its tables and exposes a small public interface (service
//! functions, DTOs, an Axum router when it gets endpoints). Modules call each
//! other only through those interfaces, never through each other's tables.
//!
//! These modules are deliberately empty boundaries for now. Business logic is
//! added incrementally with its migrations and tests; see `docs/DEVELOPMENT_ROADMAP.md`.

pub mod audit;
pub mod auth;
pub mod businesses;
pub mod evidence;
pub mod extraction;
pub mod incidents;
pub mod payments;
pub mod risk_engine;
pub mod threat_graph;
pub mod vendors;
