//! Core Rust engine for the VietSage Android app (Scan & BuongPhong).
//!
//! This crate owns all non-UI business logic, API clients, document parsers,
//! local persistence, realtime sync, and auto-update checks so the Kotlin
//! Android shell stays minimal and lightweight.

pub mod auth;
pub mod buongphong;
pub mod config;
pub mod error;
#[allow(unsafe_code)]
pub mod ffi;
pub mod scan;
pub mod update;

pub use config::{DEFAULT_BASE_URL, normalize_base_url};
pub use error::{CoreError, CoreResult};

uniffi::setup_scaffolding!();
