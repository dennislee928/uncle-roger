//! Ward node: responder end of the E2EE session, AI gateway, crisis handling
//! and the CBT agents.
#![forbid(unsafe_code)]

pub mod admin;
pub mod agent;
pub mod app;
pub mod cbt;
pub mod eval;
pub mod fetch;
pub mod model;
pub mod notify;
pub mod policy;
pub mod safety;
pub mod spec;
mod transport;
pub mod vault;

pub use transport::run;
