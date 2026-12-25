//! Unified authentication models and role-based module routing (Scan & BuongPhong).

pub mod models;

pub use models::{
    AppModule, UnifiedAccountSummary, UnifiedLoginMode, is_housekeeping_email_hint,
    is_housekeeping_or_service_role, is_reception_or_scanner_role,
    resolve_module_from_roles_and_permissions,
};
