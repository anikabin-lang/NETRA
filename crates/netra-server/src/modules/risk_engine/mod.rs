//! **risk_engine** (Module 4, Context-Aware Risk Engine): deterministic
//! rules, bounded AI signals, optional ML, and explainable assessments.
//!
//! Status: [`advisory`] + [`routes`] serve advisory NETRA-BEC predictions from the
//! isolated inference worker (not adopted; never authoritative). Otherwise only contracts exist: [`classifier`] (legacy 6-class signal contract)
//! and [`contracts`] (extraction, business context, adopted vs shadow model
//! outputs). [`observe`] + [`business_context`] implement the deterministic vendor-context rules
//! (Day 3): evidence claims compared with verified vendor records. Weighted scoring is not
//! implemented; outcomes are `requires_verification` / `no_discrepancy_found` / `insufficient_context`.

pub mod advisory;
pub mod business_context;
pub mod classifier;
pub mod contracts;
pub mod observe;
pub mod routes;
