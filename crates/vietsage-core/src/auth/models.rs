//! Unified authentication models and role-based module classification.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};

const HOUSEKEEPING_ROLE_MARKERS: &[&str] = &[
    "HOUSEKEEPING",
    "BUONG_PHONG",
    "BUONGPHONG",
    "BUỒNG PHÒNG",
    "PHUC_VU",
    "PHUCVU",
    "PHỤC VỤ",
    "SERVICE",
    "WAITER",
    "CLEANER",
    "MAID",
];

const RECEPTION_ROLE_MARKERS: &[&str] = &[
    "RECEPTION",
    "LE_TAN",
    "LETAN",
    "LỄ TÂN",
    "FRONT_DESK",
    "FRONTDESK",
    "SCANNER",
    "ADMIN",
    "OWNER",
    "MANAGER",
    "QUẢN LÝ",
];

const HOUSEKEEPING_PERMISSION_MARKERS: &[&str] = &[
    "HOUSEKEEPING",
    "BUONG_PHONG",
    "BUONGPHONG",
    "ROOM_CLEAN",
    "CLEANING",
    "PHUC_VU",
    "SERVICE",
];

const SCAN_PERMISSION_MARKERS: &[&str] = &[
    "SCAN",
    "RECEPTION",
    "FRONT_DESK",
    "FRONTDESK",
    "CHECKIN",
    "CHECK_IN",
    "BOOKING",
    "GUEST_ID",
    "CCCD",
    "PASSPORT",
    "ADMIN",
    "OWNER",
];

/// Active functional module inside the unified VietSage Khach San app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppModule {
    /// Reception / ID-card and passport scanning module.
    Scan,
    /// Housekeeping and room-service module (`Buồng phòng`).
    BuongPhong,
}

impl AppModule {
    /// Returns the canonical persistence key for this module.
    #[must_use]
    pub const fn storage_key(self) -> &'static str {
        match self {
            Self::Scan => "scan",
            Self::BuongPhong => "buong_phong",
        }
    }

    /// Returns the user-facing Vietnamese display name for this module.
    #[must_use]
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Scan => "Scan giấy tờ",
            Self::BuongPhong => "Buồng phòng",
        }
    }

    /// Parses a persisted storage key into an [`AppModule`], if recognized.
    #[must_use]
    pub fn from_storage_key(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "scan" => Some(Self::Scan),
            "buong_phong" | "buongphong" | "housekeeping" => Some(Self::BuongPhong),
            _ => None,
        }
    }
}

impl fmt::Display for AppModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.storage_key())
    }
}

impl FromStr for AppModule {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        Self::from_storage_key(s).ok_or_else(|| CoreError::InvalidInput {
            reason: format!("unknown app module: {s}"),
        })
    }
}

/// Login routing mode selected by the user when signing in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnifiedLoginMode {
    /// Automatically detect whether the account belongs to Scan or Buong Phong.
    #[default]
    Auto,
    /// Authenticate directly against the Scan (reception) module.
    Scan,
    /// Authenticate directly against the Buong Phong (housekeeping) module.
    BuongPhong,
}

impl UnifiedLoginMode {
    /// Returns the canonical string identifier for this login mode.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Scan => "scan",
            Self::BuongPhong => "buong_phong",
        }
    }
}

impl fmt::Display for UnifiedLoginMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for UnifiedLoginMode {
    type Err = CoreError;

    fn from_str(s: &str) -> CoreResult<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "scan" => Ok(Self::Scan),
            "buong_phong" | "buongphong" | "housekeeping" => Ok(Self::BuongPhong),
            _ => Err(CoreError::InvalidInput {
                reason: format!("unknown unified login mode: {s}"),
            }),
        }
    }
}

/// Normalized account summary shared between Scan and Buong Phong modules.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UnifiedAccountSummary {
    /// Active functional module for this account.
    pub module: AppModule,
    /// Account email address.
    pub email: String,
    /// Human-readable staff or user display name.
    #[serde(default)]
    pub display_name: String,
    /// Human-readable role name.
    #[serde(default)]
    pub role_name: String,
    /// Machine role code (empty when not returned by the endpoint).
    #[serde(default)]
    pub role_code: String,
    /// Active hotel identifier.
    #[serde(default)]
    pub hotel_id: String,
    /// Active hotel display name.
    #[serde(default)]
    pub hotel_name: String,
}

impl UnifiedAccountSummary {
    /// Creates a minimal account summary with the given module and email.
    #[must_use]
    pub fn new(module: AppModule, email: impl Into<String>) -> Self {
        Self {
            module,
            email: email.into(),
            display_name: String::new(),
            role_name: String::new(),
            role_code: String::new(),
            hotel_id: String::new(),
            hotel_name: String::new(),
        }
    }

    /// Returns `display_name` when non-empty, falling back to `email`.
    #[must_use]
    pub fn effective_display_name(&self) -> &str {
        if self.display_name.trim().is_empty() {
            &self.email
        } else {
            &self.display_name
        }
    }

    /// Returns `role_name` when non-empty, falling back to `role_code`.
    #[must_use]
    pub fn effective_role_label(&self) -> &str {
        if self.role_name.trim().is_empty() {
            &self.role_code
        } else {
            &self.role_name
        }
    }
}

fn contains_any_marker(text: &str, markers: &[&str]) -> bool {
    let upper = text.trim().to_uppercase();
    if upper.is_empty() {
        return false;
    }
    markers.iter().any(|marker| upper.contains(marker))
}

/// Returns `true` if `role_code` or `role_name` matches a housekeeping or service role.
#[must_use]
pub fn is_housekeeping_or_service_role(role_code: &str, role_name: &str) -> bool {
    contains_any_marker(role_code, HOUSEKEEPING_ROLE_MARKERS)
        || contains_any_marker(role_name, HOUSEKEEPING_ROLE_MARKERS)
}

/// Returns `true` if `role_code` or `role_name` matches a reception, scanner, or management role.
#[must_use]
pub fn is_reception_or_scanner_role(role_code: &str, role_name: &str) -> bool {
    contains_any_marker(role_code, RECEPTION_ROLE_MARKERS)
        || contains_any_marker(role_name, RECEPTION_ROLE_MARKERS)
}

/// Returns `true` if the email prefix or local-part hints at a housekeeping/service account.
#[must_use]
pub fn is_housekeeping_email_hint(email: &str) -> bool {
    let lower = email.trim().to_lowercase();
    lower.starts_with("housekeeping")
        || lower.starts_with("buongphong")
        || lower.starts_with("buong_phong")
        || lower.starts_with("phucvu")
        || lower.contains("housekeeping@")
        || lower.contains("buongphong@")
        || lower.contains("phucvu@")
}

/// Decides which [`AppModule`] should open based on account email, roles, and permissions.
///
/// Precedence:
/// 1. Explicit role markers: housekeeping/service roles route to [`AppModule::BuongPhong`]
///    unless the account also holds a reception/scanner/management role.
/// 2. Explicit permission markers when roles are absent or unrecognized.
/// 3. Email heuristic via [`is_housekeeping_email_hint`], defaulting to [`AppModule::Scan`].
#[must_use]
pub fn resolve_module_from_roles_and_permissions(
    email: &str,
    roles: &[String],
    permissions: &[String],
) -> AppModule {
    let has_hk_role = roles
        .iter()
        .any(|role| contains_any_marker(role, HOUSEKEEPING_ROLE_MARKERS));
    let has_reception_role = roles
        .iter()
        .any(|role| contains_any_marker(role, RECEPTION_ROLE_MARKERS));

    if has_hk_role && !has_reception_role {
        return AppModule::BuongPhong;
    }
    if has_reception_role {
        return AppModule::Scan;
    }

    let has_hk_perm = permissions
        .iter()
        .any(|perm| contains_any_marker(perm, HOUSEKEEPING_PERMISSION_MARKERS));
    let has_scan_perm = permissions
        .iter()
        .any(|perm| contains_any_marker(perm, SCAN_PERMISSION_MARKERS));

    if has_hk_perm && !has_scan_perm {
        return AppModule::BuongPhong;
    }
    if has_scan_perm {
        return AppModule::Scan;
    }

    if is_housekeeping_email_hint(email) {
        AppModule::BuongPhong
    } else {
        AppModule::Scan
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn app_module_storage_key_round_trip() {
        assert_eq!(AppModule::Scan.storage_key(), "scan");
        assert_eq!(AppModule::BuongPhong.storage_key(), "buong_phong");
        assert_eq!(AppModule::from_storage_key("scan"), Some(AppModule::Scan));
        assert_eq!(
            AppModule::from_storage_key("  BUONG_PHONG "),
            Some(AppModule::BuongPhong)
        );
        assert_eq!(
            AppModule::from_storage_key("buongphong"),
            Some(AppModule::BuongPhong)
        );
        assert_eq!(
            AppModule::from_storage_key("housekeeping"),
            Some(AppModule::BuongPhong)
        );
        assert_eq!(AppModule::from_storage_key("unknown"), None);
    }

    #[test]
    fn app_module_display_and_from_str() {
        assert_eq!(AppModule::Scan.display_name(), "Scan giấy tờ");
        assert_eq!(AppModule::BuongPhong.display_name(), "Buồng phòng");
        assert_eq!(AppModule::from_str("scan").ok(), Some(AppModule::Scan));
        assert!(matches!(
            AppModule::from_str("invalid"),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn unified_login_mode_parsing_and_default() {
        assert_eq!(UnifiedLoginMode::default(), UnifiedLoginMode::Auto);
        assert_eq!(
            UnifiedLoginMode::from_str("auto").ok(),
            Some(UnifiedLoginMode::Auto)
        );
        assert_eq!(
            UnifiedLoginMode::from_str("SCAN").ok(),
            Some(UnifiedLoginMode::Scan)
        );
        assert_eq!(
            UnifiedLoginMode::from_str("housekeeping").ok(),
            Some(UnifiedLoginMode::BuongPhong)
        );
        assert!(matches!(
            UnifiedLoginMode::from_str("other"),
            Err(CoreError::InvalidInput { .. })
        ));
    }

    #[test]
    fn housekeeping_email_hints_match_expected_patterns() {
        assert!(is_housekeeping_email_hint("housekeeping@hotel.vn"));
        assert!(is_housekeeping_email_hint("  BuongPhong1@hotel.vn "));
        assert!(is_housekeeping_email_hint("buong_phong.a@hotel.vn"));
        assert!(is_housekeeping_email_hint("phucvu2@hotel.vn"));
        assert!(is_housekeeping_email_hint("team.housekeeping@hotel.vn"));
        assert!(is_housekeeping_email_hint("staff.buongphong@hotel.vn"));
        assert!(is_housekeeping_email_hint("ca1.phucvu@hotel.vn"));

        assert!(!is_housekeeping_email_hint("letan@hotel.vn"));
        assert!(!is_housekeeping_email_hint("manager@housekeeping.vn"));
        assert!(!is_housekeeping_email_hint("admin@vietsage.com"));
    }

    #[test]
    fn role_classification_handles_vietnamese_and_english_markers() {
        assert!(is_housekeeping_or_service_role("HOUSEKEEPING", ""));
        assert!(is_housekeeping_or_service_role("", "Nhân viên Buồng phòng"));
        assert!(is_housekeeping_or_service_role("WAITER", "Phục vụ"));
        assert!(!is_housekeeping_or_service_role("RECEPTION", "Lễ tân"));

        assert!(is_reception_or_scanner_role("FRONT_DESK", ""));
        assert!(is_reception_or_scanner_role("", "Lễ tân ca sáng"));
        assert!(is_reception_or_scanner_role("", "Quản lý khách sạn"));
        assert!(!is_reception_or_scanner_role("CLEANER", "Buồng phòng"));
    }

    #[test]
    fn resolve_module_routes_pure_housekeeping_to_buong_phong() {
        let roles = to_strings(&["HOUSEKEEPING", "Nhân viên buồng phòng"]);
        let module = resolve_module_from_roles_and_permissions("lan@hotel.vn", &roles, &[]);
        assert_eq!(module, AppModule::BuongPhong);
    }

    #[test]
    fn resolve_module_prefers_scan_for_dual_reception_and_housekeeping_roles() {
        let roles = to_strings(&["HOUSEKEEPING", "MANAGER"]);
        let module =
            resolve_module_from_roles_and_permissions("housekeeping@hotel.vn", &roles, &[]);
        assert_eq!(module, AppModule::Scan);
    }

    #[test]
    fn resolve_module_falls_back_to_permissions_when_roles_are_empty() {
        let hk_perms = to_strings(&["housekeeping:tasks:read", "cleaning:update"]);
        assert_eq!(
            resolve_module_from_roles_and_permissions("staff@hotel.vn", &[], &hk_perms),
            AppModule::BuongPhong
        );

        let mixed_perms = to_strings(&["housekeeping:tasks:read", "scan:document"]);
        assert_eq!(
            resolve_module_from_roles_and_permissions("staff@hotel.vn", &[], &mixed_perms),
            AppModule::Scan
        );
    }

    #[test]
    fn resolve_module_falls_back_to_email_hint_then_scan() {
        assert_eq!(
            resolve_module_from_roles_and_permissions("buongphong@hotel.vn", &[], &[]),
            AppModule::BuongPhong
        );
        assert_eq!(
            resolve_module_from_roles_and_permissions("reception@hotel.vn", &[], &[]),
            AppModule::Scan
        );
    }

    #[test]
    fn account_summary_effective_helpers_fall_back_gracefully() {
        let mut summary = UnifiedAccountSummary::new(AppModule::Scan, "letan@hotel.vn");
        assert_eq!(summary.effective_display_name(), "letan@hotel.vn");
        assert_eq!(summary.effective_role_label(), "");

        summary.display_name = "Nguyễn Lan".to_owned();
        summary.role_code = "RECEPTION".to_owned();
        assert_eq!(summary.effective_display_name(), "Nguyễn Lan");
        assert_eq!(summary.effective_role_label(), "RECEPTION");

        summary.role_name = "Lễ tân".to_owned();
        assert_eq!(summary.effective_role_label(), "Lễ tân");
    }
}
