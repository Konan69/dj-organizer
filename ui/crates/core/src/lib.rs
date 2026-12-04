//! Shared types for every crate: the data model, the `Action` control surface and data paths.
//! UI clicks, the in-app agent and external MCP clients all send an `Action` to the app's one
//! dispatcher (`crates/app`), which calls into the backend crates.

pub mod action;
pub mod model;
pub mod paths;

pub use action::Action;
