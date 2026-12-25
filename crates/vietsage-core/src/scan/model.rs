//! Data models for the VietSage scan module.

use chrono::{DateTime, Datelike, Duration, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Information about a hotel accessible to a scanner account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HotelInfo {
    /// Unique hotel identifier.
    #[serde(default)]
    pub id: String,
    /// Short hotel code.
    #[serde(default)]
    pub code: String,
    /// Human-readable hotel name.
    #[serde(default)]
    pub name: String,
    /// Whether the account may use the scanner feature for this hotel.
    #[serde(default = "default_true")]
    pub can_use_scanner: bool,
    /// Whether the account may use corridor camera features for this hotel.
    #[serde(default)]
    pub can_use_camera: bool,
    /// Whether a scanner station is bound for this hotel.
    #[serde(default)]
    pub bound: bool,
    /// Whether the hotel's desktop check-in receiver is currently online.
    #[serde(default)]
    pub online: bool,
}

const fn default_true() -> bool {
    true
}

impl HotelInfo {
    /// Parses a [`HotelInfo`] from a permissive JSON object matching Flutter's `HotelInfo.fromJson`.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        let id = json_to_string(obj.get("id"));
        if id.is_empty() {
            return None;
        }
        Some(Self {
            id,
            code: json_to_string(obj.get("code")),
            name: json_to_string(obj.get("name")),
            can_use_scanner: obj.get("canUseScanner").and_then(Value::as_bool) != Some(false),
            can_use_camera: obj.get("canUseCamera").and_then(Value::as_bool) == Some(true),
            bound: obj.get("bound").and_then(Value::as_bool) == Some(true),
            online: obj.get("online").and_then(Value::as_bool) == Some(true),
        })
    }
}

/// Default device name for mobile scanner sessions.
pub const DEFAULT_DEVICE_NAME: &str = "VietSage Scan Mobile";

/// Authenticated scanner account session persisted locally on device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthSession {
    /// Short-lived JWT access token.
    #[serde(default)]
    pub access_token: String,
    /// Rotating refresh token.
    #[serde(default)]
    pub refresh_token: String,
    /// Access token expiration timestamp in Unix milliseconds.
    #[serde(default)]
    pub access_token_expires_at: i64,
    /// Signed-in account email.
    #[serde(default)]
    pub email: String,
    /// Signed-in user ID.
    #[serde(default)]
    pub user_id: String,
    /// Mobile scanner session ID.
    #[serde(default)]
    pub session_id: String,
    /// Display name of the signed-in user.
    #[serde(default)]
    pub full_name: String,
    /// Backend role code.
    #[serde(default)]
    pub role_code: String,
    /// Human-readable role name.
    #[serde(default)]
    pub role_name: String,
    /// Hotels accessible to this account.
    #[serde(default)]
    pub hotels: Vec<HotelInfo>,
    /// Currently selected hotel ID, if any.
    #[serde(default)]
    pub selected_hotel_id: Option<String>,
    /// Push delivery scope: `"SELF"` or `"HOTEL_DESK"`.
    #[serde(default = "default_scope")]
    pub scope: String,
    /// Device label attached to push payloads.
    #[serde(default = "default_device_name")]
    pub device_name: String,
}

fn default_scope() -> String {
    "SELF".to_owned()
}

fn default_device_name() -> String {
    DEFAULT_DEVICE_NAME.to_owned()
}

impl AuthSession {
    /// Returns `true` when push scope targets the shared hotel desk (`"HOTEL_DESK"`).
    #[must_use]
    pub fn is_hotel_desk_scope(&self) -> bool {
        self.scope == "HOTEL_DESK"
    }

    /// Returns the currently selected hotel ID if still present in [`Self::hotels`],
    /// otherwise falls back to the first hotel ID.
    #[must_use]
    pub fn effective_hotel_id(&self) -> Option<&str> {
        if let Some(ref selected) = self.selected_hotel_id
            && self.hotels.iter().any(|h| h.id == *selected)
        {
            return Some(selected.as_str());
        }
        self.hotels.first().map(|h| h.id.as_str())
    }

    /// Returns the [`HotelInfo`] corresponding to [`Self::effective_hotel_id`].
    #[must_use]
    pub fn selected_hotel(&self) -> Option<&HotelInfo> {
        let id = self.effective_hotel_id()?;
        self.hotels.iter().find(|h| h.id == id)
    }

    /// Returns `true` when the access token expires within 60 seconds of `now`.
    #[must_use]
    pub fn needs_proactive_refresh(&self, now: DateTime<Utc>) -> bool {
        self.access_token_expires_at > 0
            && now.timestamp_millis() > self.access_token_expires_at - 60_000
    }

    /// Builds an [`AuthSession`] from a `/api/auth/scanner/account/login` JSON payload.
    #[must_use]
    pub fn from_login_response(
        json: &Value,
        existing_hotel_id: Option<&str>,
        scope: &str,
        device_name: &str,
    ) -> Self {
        let hotels: Vec<HotelInfo> = json
            .get("hotels")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(HotelInfo::from_json_value).collect())
            .unwrap_or_default();

        let resolved_hotel_id = existing_hotel_id
            .filter(|id| hotels.iter().any(|h| h.id == *id))
            .map(str::to_owned)
            .or_else(|| hotels.first().map(|h| h.id.clone()));

        Self {
            access_token: json_to_string(json.get("accessToken")),
            refresh_token: json_to_string(json.get("refreshToken")),
            access_token_expires_at: parse_i64(json.get("accessTokenExpiresAt")),
            email: json_to_string(json.get("email")),
            user_id: json_to_string(json.get("userId")),
            session_id: json_to_string(json.get("sessionId")),
            full_name: json_to_string(json.get("fullName")),
            role_code: json_to_string(json.get("roleCode")),
            role_name: json_to_string(json.get("roleName")),
            hotels,
            selected_hotel_id: resolved_hotel_id,
            scope: if scope == "HOTEL_DESK" {
                "HOTEL_DESK".to_owned()
            } else {
                "SELF".to_owned()
            },
            device_name: if device_name.trim().is_empty() {
                DEFAULT_DEVICE_NAME.to_owned()
            } else {
                device_name.trim().to_owned()
            },
        }
    }

    /// Restores an [`AuthSession`] from a locally persisted JSON object.
    #[must_use]
    pub fn from_storage_json(json: &Value) -> Self {
        let hotels: Vec<HotelInfo> = json
            .get("hotels")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(HotelInfo::from_json_value).collect())
            .unwrap_or_default();

        let scope = if json.get("scope").and_then(Value::as_str) == Some("HOTEL_DESK") {
            "HOTEL_DESK".to_owned()
        } else {
            "SELF".to_owned()
        };

        let raw_device = json_to_string(json.get("deviceName"));
        let device_name = if raw_device.trim().is_empty() {
            DEFAULT_DEVICE_NAME.to_owned()
        } else {
            raw_device.trim().to_owned()
        };

        Self {
            access_token: json_to_string(json.get("accessToken")),
            refresh_token: json_to_string(json.get("refreshToken")),
            access_token_expires_at: parse_i64(json.get("accessTokenExpiresAt")),
            email: json_to_string(json.get("email")),
            user_id: json_to_string(json.get("userId")),
            session_id: json_to_string(json.get("sessionId")),
            full_name: json_to_string(json.get("fullName")),
            role_code: json_to_string(json.get("roleCode")),
            role_name: json_to_string(json.get("roleName")),
            hotels,
            selected_hotel_id: json
                .get("selectedHotelId")
                .and_then(|v| if v.is_null() { None } else { Some(json_to_string(Some(v))) })
                .filter(|s| !s.is_empty()),
            scope,
            device_name,
        }
    }

    /// Serializes this session into the storage JSON format (normalizing `selectedHotelId`).
    #[must_use]
    pub fn to_storage_json(&self) -> Value {
        let mut normalized = self.clone();
        normalized.selected_hotel_id = self.effective_hotel_id().map(str::to_owned);
        serde_json::to_value(normalized).unwrap_or(Value::Null)
    }
}

/// Result of pushing one or more scanned records to the VietSage desktop receiver.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobilePushResult {
    /// Transfer correlation ID.
    #[serde(default)]
    pub transfer_id: String,
    /// Whether at least one desktop check-in box received the payload.
    #[serde(default)]
    pub delivered: bool,
    /// Number of desktop targets that received the payload.
    #[serde(default)]
    pub delivered_count: i64,
    /// Label of the receiving check-in box, if any.
    #[serde(default)]
    pub target_label: Option<String>,
    /// Context identifier of the receiving check-in box, if any.
    #[serde(default)]
    pub target_context: Option<String>,
    /// Server-provided non-delivery reason (e.g., `"NO_ACTIVE_CHECKIN_BOX"`).
    #[serde(default)]
    pub reason: Option<String>,
    /// Number of guest records processed.
    #[serde(default)]
    pub guest_count: i64,
    /// Deduplicated list of missing BCA declaration fields reported by the backend.
    #[serde(default)]
    pub missing_bca_fields: Vec<String>,
    /// Backend or transport error code, if any.
    #[serde(default)]
    pub error_code: Option<String>,
    /// Human-readable Vietnamese error message, if any.
    #[serde(default)]
    pub error_message: Option<String>,
    /// Suggested retry delay in seconds when rate-limited (HTTP 429).
    #[serde(default)]
    pub retry_after_seconds: Option<u64>,
    /// Whether the failure was caused by a transient network/503 issue.
    #[serde(default)]
    pub is_network_error: bool,
    /// Whether the failure indicates an expired/revoked auth session.
    #[serde(default)]
    pub is_auth_expired: bool,
}

impl MobilePushResult {
    /// Returns `true` when `error_message` is present and non-empty.
    #[must_use]
    pub fn has_error(&self) -> bool {
        self.error_message
            .as_deref()
            .is_some_and(|msg| !msg.is_empty())
    }

    /// Returns `true` when the request succeeded but no desktop check-in box was open.
    #[must_use]
    pub fn is_no_active_check_in_box(&self) -> bool {
        !self.delivered
            && !self.has_error()
            && self.reason.as_deref() == Some("NO_ACTIVE_CHECKIN_BOX")
    }

    /// Parses a successful `/push` JSON response into [`MobilePushResult`].
    #[must_use]
    pub fn from_success_json(json: &Value) -> Self {
        let mut missing_bca_fields = Vec::new();
        if let Some(guests) = json.get("guests").and_then(Value::as_array) {
            for guest in guests {
                if let Some(fields) = guest.get("missingBcaFields").and_then(Value::as_array) {
                    for field in fields {
                        let s = json_to_string(Some(field));
                        let trimmed = s.trim();
                        if !trimmed.is_empty() && !missing_bca_fields.iter().any(|x| x == trimmed) {
                            missing_bca_fields.push(trimmed.to_owned());
                        }
                    }
                }
            }
        }

        Self {
            transfer_id: json_to_string(json.get("transferId")),
            delivered: json.get("delivered").and_then(Value::as_bool) == Some(true),
            delivered_count: parse_i64(json.get("deliveredCount")),
            target_label: opt_non_null_string(json.get("targetLabel")),
            target_context: opt_non_null_string(json.get("targetContext")),
            reason: opt_non_null_string(json.get("reason")),
            guest_count: parse_i64(json.get("guestCount")),
            missing_bca_fields,
            error_code: None,
            error_message: None,
            retry_after_seconds: None,
            is_network_error: false,
            is_auth_expired: false,
        }
    }
}

/// Active desktop check-in modal target reported by `/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveCheckInTarget {
    /// Human-readable label of the target check-in box.
    #[serde(default)]
    pub target_label: String,
    /// Context identifier of the target check-in box.
    #[serde(default)]
    pub target_context: String,
    /// Whether the target belongs to the same signed-in user session.
    #[serde(default)]
    pub own_session: bool,
}

impl ActiveCheckInTarget {
    /// Parses an [`ActiveCheckInTarget`] from a permissive JSON object.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Option<Self> {
        let obj = value.as_object()?;
        Some(Self {
            target_label: json_to_string(obj.get("targetLabel")),
            target_context: json_to_string(obj.get("targetContext")),
            own_session: obj.get("ownSession").and_then(Value::as_bool) == Some(true),
        })
    }
}

/// Live intake availability for a hotel returned by `GET /api/mobile-intake/hotels/{hotelId}/status`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileIntakeStatus {
    /// Total active check-in boxes for the hotel.
    #[serde(default)]
    pub active_check_in_boxes: i64,
    /// Active check-in boxes belonging to the current user.
    #[serde(default)]
    pub self_active_check_in_boxes: i64,
    /// Detailed list of active check-in targets.
    #[serde(default)]
    pub active_targets: Vec<ActiveCheckInTarget>,
}

impl MobileIntakeStatus {
    /// Parses a [`MobileIntakeStatus`] from a permissive JSON object.
    #[must_use]
    pub fn from_json_value(json: &Value) -> Self {
        let active_targets = json
            .get("activeTargets")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(ActiveCheckInTarget::from_json_value)
                    .collect()
            })
            .unwrap_or_default();

        Self {
            active_check_in_boxes: parse_i64(json.get("activeCheckInBoxes")),
            self_active_check_in_boxes: parse_i64(json.get("selfActiveCheckInBoxes")),
            active_targets,
        }
    }
}

/// Category of scanned identity document or barcode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentType {
    /// Vietnam CCCD / Thẻ Căn cước / VNeID.
    Cccd,
    /// International or Vietnamese passport.
    Passport,
    /// Generic 1D barcode or non-identity QR code.
    Barcode,
}

impl DocumentType {
    /// Stable database and API string code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Cccd => "cccd",
            Self::Passport => "passport",
            Self::Barcode => "barcode",
        }
    }

    /// Vietnamese UI display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cccd => "CCCD / Căn cước",
            Self::Passport => "Hộ chiếu",
            Self::Barcode => "Mã vạch / QR",
        }
    }

    /// Resolves a [`DocumentType`] from its string code, defaulting to [`Self::Cccd`].
    #[must_use]
    pub fn from_code(code: Option<&str>) -> Self {
        match code {
            Some("passport") => Self::Passport,
            Some("barcode") => Self::Barcode,
            _ => Self::Cccd,
        }
    }
}

/// Source pipeline that produced a [`ScanRecord`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanSource {
    /// QR code on CCCD or VNeID.
    CccdQr,
    /// Back-side TD1 MRZ on CCCD.
    CccdMrz,
    /// Fallback OCR on VNeID / front CCCD image.
    VneidOcr,
    /// TD3 MRZ on passport bio page.
    PassportMrz,
    /// Generic live barcode / QR scan.
    Barcode,
    /// Static image imported from gallery.
    Gallery,
}

impl ScanSource {
    /// Stable database string code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::CccdQr => "cccd_qr",
            Self::CccdMrz => "cccd_mrz",
            Self::VneidOcr => "vneid_ocr",
            Self::PassportMrz => "passport_mrz",
            Self::Barcode => "barcode",
            Self::Gallery => "gallery",
        }
    }

    /// Vietnamese UI display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::CccdQr => "QR CCCD / VNeID",
            Self::CccdMrz => "MRZ mặt sau CCCD",
            Self::VneidOcr => "Quét trực tiếp ảnh VNeID / CCCD",
            Self::PassportMrz => "MRZ Hộ chiếu",
            Self::Barcode => "Mã vạch / QR",
            Self::Gallery => "Ảnh từ thư viện",
        }
    }

    /// Resolves a [`ScanSource`] from its string code, defaulting to [`Self::CccdQr`].
    #[must_use]
    pub fn from_code(code: Option<&str>) -> Self {
        match code {
            Some("cccd_mrz") => Self::CccdMrz,
            Some("vneid_ocr") => Self::VneidOcr,
            Some("passport_mrz") => Self::PassportMrz,
            Some("barcode") => Self::Barcode,
            Some("gallery") => Self::Gallery,
            _ => Self::CccdQr,
        }
    }
}

/// Outcome status of a scan history entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanStatus {
    /// Decoded and persisted successfully.
    Success,
    /// Logged duplicate scan on the same calendar day.
    Duplicate,
    /// Failed or malformed scan attempt.
    Failed,
}

impl ScanStatus {
    /// Stable database string code.
    #[must_use]
    pub const fn code(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Duplicate => "duplicate",
            Self::Failed => "failed",
        }
    }

    /// Vietnamese UI display label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Success => "Thành công",
            Self::Duplicate => "Trùng",
            Self::Failed => "Thất bại",
        }
    }

    /// Resolves a [`ScanStatus`] from its string code, defaulting to [`Self::Success`].
    #[must_use]
    pub fn from_code(code: Option<&str>) -> Self {
        match code {
            Some("duplicate") => Self::Duplicate,
            Some("failed") => Self::Failed,
            _ => Self::Success,
        }
    }
}

/// One scanned identity document or barcode record stored in local SQLite history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanRecord {
    /// Auto-increment SQLite primary key, if persisted.
    #[serde(default)]
    pub id: Option<i64>,
    /// Document category.
    pub document_type: DocumentType,
    /// Pipeline that produced the record.
    pub scan_source: ScanSource,
    /// Primary document number (12-digit CCCD, passport number, or barcode value).
    pub document_number: String,
    /// Legacy 9-digit CMND number or passport personal ID.
    #[serde(default)]
    pub old_id_number: String,
    /// Full name of the document holder (or barcode format label for generic barcodes).
    pub full_name: String,
    /// Date of birth formatted as `DD/MM/YYYY`.
    #[serde(default)]
    pub date_of_birth: String,
    /// Normalized gender (`"Nam"`, `"Nữ"`, or raw fallback).
    #[serde(default)]
    pub gender: String,
    /// Human-readable nationality name.
    #[serde(default)]
    pub nationality: String,
    /// ISO 3166-1 alpha-3 issuing country code (e.g., `"VNM"`).
    #[serde(default)]
    pub issuing_country: String,
    /// Place of residence / permanent address.
    #[serde(default)]
    pub address: String,
    /// Issue date formatted as `DD/MM/YYYY`.
    #[serde(default)]
    pub issue_date: String,
    /// Expiry date formatted as `DD/MM/YYYY`.
    #[serde(default)]
    pub expiry_date: String,
    /// Operator note.
    #[serde(default)]
    pub note: String,
    /// Raw QR, MRZ, or OCR payload.
    #[serde(default)]
    pub raw_data: String,
    /// Outcome status of the scan.
    #[serde(default = "default_scan_status")]
    pub scan_status: ScanStatus,
    /// Diagnostic or status detail message.
    #[serde(default)]
    pub status_message: String,
    /// Local path to captured or imported image, if any.
    #[serde(default)]
    pub image_path: String,
    /// UTC timestamp when the scan occurred.
    pub scanned_at: DateTime<Utc>,
}

const fn default_scan_status() -> ScanStatus {
    ScanStatus::Success
}

impl ScanRecord {
    /// Returns `true` when [`Self::scan_status`] is [`ScanStatus::Failed`].
    #[must_use]
    pub const fn is_failed(&self) -> bool {
        matches!(self.scan_status, ScanStatus::Failed)
    }

    /// Returns `true` when [`Self::scan_status`] is [`ScanStatus::Duplicate`].
    #[must_use]
    pub const fn is_duplicate_status(&self) -> bool {
        matches!(self.scan_status, ScanStatus::Duplicate)
    }

    /// Formats the record as a Vietnamese clipboard-ready text block matching Flutter's `toCopyableText`.
    #[must_use]
    pub fn to_copyable_text(&self) -> String {
        let mut lines = Vec::new();
        lines.push(format!("Trạng thái: {}", self.scan_status.label()));

        if self.is_failed() {
            if !self.full_name.is_empty() {
                lines.push(format!("Nguồn/Tệp: {}", self.full_name));
            }
            if !self.status_message.is_empty() {
                lines.push(format!("Chi tiết lỗi: {}", self.status_message));
            }
            if !self.image_path.is_empty() {
                lines.push(format!("Ảnh: {}", self.image_path));
            }
            if !self.note.is_empty() {
                lines.push(format!("Ghi chú: {}", self.note));
            }
            lines.push(format!(
                "Thời gian quét: {}",
                self.scanned_at.format("%d/%m/%Y %H:%M")
            ));
            return lines.join("\n");
        }

        lines.push(format!("Loại: {}", self.document_type.label()));
        if self.document_type == DocumentType::Barcode {
            lines.push(format!("Mã quét được: {}", self.document_number));
            if !self.full_name.is_empty() {
                lines.push(format!("Định dạng: {}", self.full_name));
            }
            if !self.raw_data.is_empty() && self.raw_data != self.document_number {
                lines.push(format!("Nội dung: {}", self.raw_data));
            }
        } else {
            let num_label = if self.document_type == DocumentType::Passport {
                "Số hộ chiếu"
            } else {
                "Số CCCD"
            };
            lines.push(format!("{num_label}: {}", self.document_number));
            if !self.old_id_number.is_empty() {
                let old_label = if self.document_type == DocumentType::Passport {
                    "Số định danh/CCCD"
                } else {
                    "Số CMND cũ"
                };
                lines.push(format!("{old_label}: {}", self.old_id_number));
            }
            if !self.full_name.is_empty() {
                lines.push(format!("Họ và tên: {}", self.full_name));
            }
            if !self.date_of_birth.is_empty() {
                lines.push(format!("Ngày sinh: {}", self.date_of_birth));
            }
            if !self.gender.is_empty() {
                lines.push(format!("Giới tính: {}", self.gender));
            }
            if !self.nationality.is_empty() {
                lines.push(format!("Quốc tịch: {}", self.nationality));
            }
            if !self.issue_date.is_empty() {
                lines.push(format!("Ngày cấp: {}", self.issue_date));
            }
            if !self.expiry_date.is_empty() {
                lines.push(format!("Có giá trị đến: {}", self.expiry_date));
            }
        }

        if !self.status_message.is_empty() {
            lines.push(format!("Chi tiết: {}", self.status_message));
        }
        if !self.note.is_empty() {
            lines.push(format!("Ghi chú: {}", self.note));
        }
        lines.push(format!(
            "Thời gian quét: {}",
            self.scanned_at.format("%d/%m/%Y %H:%M")
        ));
        lines.join("\n")
    }
}

/// History list filter by document type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryFilter {
    /// All document types.
    All,
    /// CCCD / VNeID only.
    Cccd,
    /// Passports only.
    Passport,
    /// Generic barcodes / QR only.
    Barcode,
}

impl HistoryFilter {
    /// Vietnamese UI filter chip label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả loại",
            Self::Cccd => "CCCD / VNeID",
            Self::Passport => "Hộ chiếu",
            Self::Barcode => "Mã vạch / QR",
        }
    }

    /// Converts to an optional [`DocumentType`] for SQLite filtering.
    #[must_use]
    pub const fn to_document_type(self) -> Option<DocumentType> {
        match self {
            Self::All => None,
            Self::Cccd => Some(DocumentType::Cccd),
            Self::Passport => Some(DocumentType::Passport),
            Self::Barcode => Some(DocumentType::Barcode),
        }
    }
}

/// History list filter by scan outcome status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryStatusFilter {
    /// All statuses.
    All,
    /// Successful scans only.
    Success,
    /// Duplicate logs only.
    Duplicate,
    /// Failed scans only.
    Failed,
}

impl HistoryStatusFilter {
    /// Vietnamese UI filter chip label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::All => "Tất cả",
            Self::Success => "Thành công",
            Self::Duplicate => "Trùng",
            Self::Failed => "Thất bại",
        }
    }

    /// Converts to an optional [`ScanStatus`] for SQLite filtering.
    #[must_use]
    pub const fn to_scan_status(self) -> Option<ScanStatus> {
        match self {
            Self::All => None,
            Self::Success => Some(ScanStatus::Success),
            Self::Duplicate => Some(ScanStatus::Duplicate),
            Self::Failed => Some(ScanStatus::Failed),
        }
    }
}

/// Granularity of a [`HistoryDateFilter`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HistoryDateMode {
    /// Unbounded (all time).
    All,
    /// Single calendar day.
    Day,
    /// Single calendar month.
    Month,
    /// Single calendar year.
    Year,
}

/// Immutable date filter supporting All / specific Day / specific Month / Year.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryDateFilter {
    /// Selected filter mode.
    pub mode: HistoryDateMode,
    /// Four-digit calendar year (0 when [`HistoryDateMode::All`]).
    pub year: i32,
    /// Calendar month `1..=12`.
    pub month: u32,
    /// Calendar day `1..=31`.
    pub day: u32,
}

impl Default for HistoryDateFilter {
    fn default() -> Self {
        Self::all()
    }
}

impl HistoryDateFilter {
    /// Creates an unbounded filter covering all time.
    #[must_use]
    pub const fn all() -> Self {
        Self {
            mode: HistoryDateMode::All,
            year: 0,
            month: 1,
            day: 1,
        }
    }

    /// Creates a filter for a single calendar day.
    #[must_use]
    pub const fn day(year: i32, month: u32, day: u32) -> Self {
        Self {
            mode: HistoryDateMode::Day,
            year,
            month,
            day,
        }
    }

    /// Creates a filter for a single calendar month.
    #[must_use]
    pub const fn month(year: i32, month: u32) -> Self {
        Self {
            mode: HistoryDateMode::Month,
            year,
            month,
            day: 1,
        }
    }

    /// Creates a filter for a single calendar year.
    #[must_use]
    pub const fn year(year: i32) -> Self {
        Self {
            mode: HistoryDateMode::Year,
            year,
            month: 1,
            day: 1,
        }
    }

    /// Returns `true` when a date restriction is active.
    #[must_use]
    pub const fn is_filtered(&self) -> bool {
        !matches!(self.mode, HistoryDateMode::All)
    }

    /// Returns `[from_date, to_date_exclusive)` bounds in UTC for SQLite range filtering.
    #[must_use]
    pub fn resolve_bounds(&self) -> (Option<DateTime<Utc>>, Option<DateTime<Utc>>) {
        match self.mode {
            HistoryDateMode::All => (None, None),
            HistoryDateMode::Day => {
                let Some(start) = Utc
                    .with_ymd_and_hms(self.year, self.month, self.day, 0, 0, 0)
                    .single()
                else {
                    return (None, None);
                };
                (Some(start), Some(start + Duration::days(1)))
            }
            HistoryDateMode::Month => {
                let Some(start) = Utc
                    .with_ymd_and_hms(self.year, self.month, 1, 0, 0, 0)
                    .single()
                else {
                    return (None, None);
                };
                let (next_year, next_month) = if self.month == 12 {
                    (self.year + 1, 1)
                } else {
                    (self.year, self.month + 1)
                };
                let end = Utc
                    .with_ymd_and_hms(next_year, next_month, 1, 0, 0, 0)
                    .single();
                (Some(start), end)
            }
            HistoryDateMode::Year => {
                let Some(start) = Utc.with_ymd_and_hms(self.year, 1, 1, 0, 0, 0).single() else {
                    return (None, None);
                };
                let end = Utc.with_ymd_and_hms(self.year + 1, 1, 1, 0, 0, 0).single();
                (Some(start), end)
            }
        }
    }

    /// Short Vietnamese button label describing the selected period.
    #[must_use]
    pub fn button_label(&self) -> String {
        match self.mode {
            HistoryDateMode::All => "Ngày / Tháng / Năm".to_owned(),
            HistoryDateMode::Day => format!("{:02}/{:02}/{}", self.day, self.month, self.year),
            HistoryDateMode::Month => format!("Tháng {:02}/{}", self.month, self.year),
            HistoryDateMode::Year => format!("Năm {}", self.year),
        }
    }

    /// Lowercase Vietnamese phrase describing the selected period.
    #[must_use]
    pub fn period_description(&self) -> String {
        match self.mode {
            HistoryDateMode::All => "tất cả thời gian".to_owned(),
            HistoryDateMode::Day => format!("ngày {}", self.button_label()),
            HistoryDateMode::Month => format!("tháng {:02}/{}", self.month, self.year),
            HistoryDateMode::Year => format!("năm {}", self.year),
        }
    }

    /// Returns the number of calendar days in `(year, month)`.
    #[must_use]
    pub fn days_in_month(year: i32, month: u32) -> u32 {
        let (next_year, next_month) = if month == 12 {
            (year + 1, 1)
        } else {
            (year, month + 1)
        };
        NaiveDate::from_ymd_opt(next_year, next_month, 1)
            .and_then(|d| d.pred_opt())
            .map_or(30, |d| d.day())
    }
}

/// Filter for batch image scan result lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchResultFilter {
    /// Show all batch items.
    All,
    /// Show successfully decoded items.
    Success,
    /// Show duplicate items.
    Duplicate,
    /// Show failed items.
    Failed,
}

/// Decoding outcome for a single item in a batch upload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatchItemStatus {
    /// Successfully decoded.
    Success,
    /// Failed to decode.
    Failed,
}

/// One decoded result (or failure) produced from an uploaded image in a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchScanItem {
    /// Local path of the uploaded image.
    pub image_path: String,
    /// Display filename of the uploaded image.
    pub file_name: String,
    /// Decoding status.
    pub status: BatchItemStatus,
    /// Decoded [`ScanRecord`] when `status` is [`BatchItemStatus::Success`].
    #[serde(default)]
    pub record: Option<ScanRecord>,
    /// Error message when `status` is [`BatchItemStatus::Failed`].
    #[serde(default)]
    pub error_message: Option<String>,
    /// Whether this item duplicates another item in the same batch.
    #[serde(default)]
    pub is_duplicate: bool,
    /// Whether this item duplicates an existing record in today's SQLite history.
    #[serde(default)]
    pub is_duplicate_in_history_today: bool,
    /// Whether this item has already been saved to SQLite history.
    #[serde(default)]
    pub is_saved_to_history: bool,
}

impl BatchScanItem {
    /// Returns the normalized deduplication key (`"<docType>:<DOC_NO>"`) or an empty string.
    #[must_use]
    pub fn dedupe_key(&self) -> String {
        let Some(ref record) = self.record else {
            return String::new();
        };
        format!(
            "{}:{}",
            record.document_type.code(),
            record.document_number.trim().to_uppercase()
        )
    }
}

pub(crate) fn json_to_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

pub(crate) fn opt_non_null_string(value: Option<&Value>) -> Option<String> {
    match value {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => Some(other.to_string()),
    }
}

pub(crate) fn parse_i64(value: Option<&Value>) -> i64 {
    match value {
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i64>().unwrap_or(0),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn auth_session_login_and_hotel_selection() {
        let payload = json!({
            "accessToken": "acc-1",
            "refreshToken": "ref-1",
            "accessTokenExpiresAt": 1_700_000_000_000_i64,
            "email": "desk@vietsage.com",
            "userId": "u1",
            "hotels": [
                { "id": "h1", "code": "SG1", "name": "Saigon 1" },
                { "id": "h2", "code": "SG2", "name": "Saigon 2", "canUseScanner": false }
            ]
        });

        let session = AuthSession::from_login_response(&payload, Some("h2"), "HOTEL_DESK", "Pixel");
        assert!(session.is_hotel_desk_scope());
        assert_eq!(session.effective_hotel_id(), Some("h2"));
        assert_eq!(session.selected_hotel().map(|h| h.code.as_str()), Some("SG2"));
        assert!(!session.hotels[1].can_use_scanner);
        assert!(session.hotels[0].can_use_scanner);

        let near_expiry = Utc.timestamp_millis_opt(1_699_999_950_000).single();
        assert!(near_expiry.is_some_and(|dt| session.needs_proactive_refresh(dt)));
    }

    #[test]
    fn history_date_filter_bounds_and_days_in_month() {
        assert_eq!(HistoryDateFilter::days_in_month(2024, 2), 29);
        assert_eq!(HistoryDateFilter::days_in_month(2025, 2), 28);
        assert_eq!(HistoryDateFilter::days_in_month(2025, 12), 31);

        let dec = HistoryDateFilter::month(2025, 12);
        let (from, to) = dec.resolve_bounds();
        assert_eq!(from.map(|d| d.format("%Y-%m-%d").to_string()).as_deref(), Some("2025-12-01"));
        assert_eq!(to.map(|d| d.format("%Y-%m-%d").to_string()).as_deref(), Some("2026-01-01"));
        assert_eq!(dec.button_label(), "Tháng 12/2025");
        assert_eq!(dec.period_description(), "tháng 12/2025");
    }

    #[test]
    fn mobile_push_result_deduplicates_missing_bca_fields() {
        let payload = json!({
            "transferId": "t-1",
            "delivered": true,
            "deliveredCount": 1,
            "guestCount": 2,
            "guests": [
                { "missingBcaFields": ["residencePlace", "gender"] },
                { "missingBcaFields": ["gender", "nationality"] }
            ]
        });
        let res = MobilePushResult::from_success_json(&payload);
        assert!(res.delivered);
        assert!(!res.has_error());
        assert_eq!(res.missing_bca_fields, vec!["residencePlace", "gender", "nationality"]);
    }
}
