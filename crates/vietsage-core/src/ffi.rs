//! UniFFI 0.28 foreign-function interface for the VietSage Android Kotlin shell.
//!
//! Exposes pure parsing/routing helpers and the stateful [`VietSageEngine`] object
//! wrapping SQLite history, Scan & BuongPhong HTTP clients, and GitHub auto-update.

use std::path::Path;
use std::str::FromStr;
use std::sync::Arc;

use chrono::{DateTime, Duration, NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};
use thiserror::Error;

use crate::auth::{
    AppModule, UnifiedAccountSummary, UnifiedLoginMode, is_housekeeping_email_hint,
    is_housekeeping_or_service_role, is_reception_or_scanner_role,
    resolve_module_from_roles_and_permissions,
};
use crate::buongphong::{
    BuongPhongApiClient, LoginRequest, RoomModel, SessionCredentials, can_complete,
    extract_qr_token_from_url, match_room_in_list, room_status_label,
};
use crate::error::CoreError;
use crate::scan::{
    AuthSession, BarcodeFormat, DetectedBarcode, DocumentType, HistoryQuery, InsertScanResult,
    MemorySessionStore, MobilePushResult, OcrInput, SESSION_STORAGE_KEY, ScanDatabase, ScanRecord,
    ScanSource, ScanStatus, SessionStore, VietSageScanApiClient, analyze_detections,
    build_csv_content, build_excel_bytes, parse_cccd_qr, parse_from_ocr_text,
    sanitize_cccd_record_for_bca, save_csv_file, save_excel_file,
};
use crate::update::{AutoUpdateClient, UpdateCheckResult};

/// Error surfaced across the UniFFI boundary to Kotlin callers.
#[derive(Debug, Error, uniffi::Error)]
pub enum FfiError {
    /// Non-HTTPS or malformed API base URL.
    #[error("Insecure API URL: {url}")]
    InsecureApiUrl {
        /// Rejected URL string.
        url: String,
    },
    /// Invalid input parameter.
    #[error("Invalid input: {reason}")]
    InvalidInput {
        /// Human-readable validation reason.
        reason: String,
    },
    /// Network or transport failure.
    #[error("Network error: {detail}")]
    Network {
        /// Transport error detail.
        detail: String,
    },
    /// Backend HTTP API error response.
    #[error("{detail}")]
    Api {
        /// HTTP status code if available.
        status_code: Option<u16>,
        /// Optional backend error code.
        error_code: Option<String>,
        /// Human-readable error message.
        detail: String,
    },
    /// Local SQLite, JSON, export, or I/O failure.
    #[error("{detail}")]
    Internal {
        /// Human-readable internal error detail.
        detail: String,
    },
}

impl From<CoreError> for FfiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::InsecureApiUrl { url } => Self::InsecureApiUrl { url },
            CoreError::InvalidInput { reason } => Self::InvalidInput { reason },
            CoreError::Network { message } => Self::Network { detail: message },
            CoreError::Api {
                status_code,
                error_code,
                message,
            } => Self::Api {
                status_code,
                error_code,
                detail: message,
            },
            CoreError::Json(e) => Self::Internal {
                detail: e.to_string(),
            },
            CoreError::Database(e) => Self::Internal {
                detail: e.to_string(),
            },
            CoreError::Io(e) => Self::Internal {
                detail: e.to_string(),
            },
            CoreError::Excel { message } => Self::Internal { detail: message },
        }
    }
}

/// Raw barcode detection passed from Android ML Kit.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiBarcodeInput {
    /// Raw string value reported by ML Kit.
    pub raw_value: Option<String>,
    /// Display string value reported by ML Kit.
    pub display_value: Option<String>,
    /// Raw decoded bytes if available.
    pub raw_bytes: Option<Vec<u8>>,
    /// Barcode symbology name (e.g. `"qr_code"`, `"code128"`, `"ean13"`).
    pub format: String,
}

/// Scanned identity document or barcode record exchanged over FFI.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FfiScanRecord {
    /// SQLite primary key if persisted.
    pub id: Option<i64>,
    /// Document category code (`"cccd"`, `"passport"`, `"barcode"`).
    pub document_type: String,
    /// Source pipeline code (`"cccd_qr"`, `"cccd_mrz"`, `"vneid_ocr"`, `"passport_mrz"`, `"barcode"`, `"gallery"`).
    pub scan_source: String,
    /// Primary document number (12-digit CCCD, passport number, or barcode value).
    pub document_number: String,
    /// Legacy 9-digit CMND number or passport personal ID.
    pub old_id_number: String,
    /// Holder full name or barcode format label.
    pub full_name: String,
    /// Date of birth formatted as `DD/MM/YYYY`.
    pub date_of_birth: String,
    /// Normalized gender (`"Nam"`, `"Nữ"`, or raw fallback).
    pub gender: String,
    /// Human-readable nationality name.
    pub nationality: String,
    /// ISO 3166-1 alpha-3 issuing country code.
    pub issuing_country: String,
    /// Permanent residence address.
    pub address: String,
    /// Issue date formatted as `DD/MM/YYYY`.
    pub issue_date: String,
    /// Expiry date formatted as `DD/MM/YYYY`.
    pub expiry_date: String,
    /// Operator note.
    pub note: String,
    /// Raw QR, MRZ, or OCR payload.
    pub raw_data: String,
    /// Outcome status code (`"success"`, `"duplicate"`, `"failed"`).
    pub scan_status: String,
    /// Diagnostic or status detail message.
    pub status_message: String,
    /// Local path to captured or imported image, if any.
    pub image_path: String,
    /// RFC 3339 UTC timestamp when the scan occurred.
    pub scanned_at_iso: String,
}

/// Result of inserting a scan record with daily deduplication.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiInsertResult {
    /// Persisted or existing same-day record.
    pub record: FfiScanRecord,
    /// `true` if the same document was already scanned today.
    pub is_duplicate_today: bool,
}

/// Result of pushing one or more scan records to the desktop check-in receiver.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiPushResult {
    /// Transfer correlation ID.
    pub transfer_id: String,
    /// Whether at least one desktop check-in box received the payload.
    pub delivered: bool,
    /// Number of desktop targets that received the payload.
    pub delivered_count: i64,
    /// Label of the receiving check-in box, if any.
    pub target_label: Option<String>,
    /// Context identifier of the receiving check-in box, if any.
    pub target_context: Option<String>,
    /// Server-provided non-delivery reason.
    pub reason: Option<String>,
    /// Number of guest records processed.
    pub guest_count: i64,
    /// Deduplicated list of missing BCA declaration fields.
    pub missing_bca_fields: Vec<String>,
    /// Backend or transport error code, if any.
    pub error_code: Option<String>,
    /// Human-readable error message, if any.
    pub error_message: Option<String>,
    /// Suggested retry delay in seconds when rate-limited.
    pub retry_after_seconds: Option<u64>,
    /// Whether the failure was caused by a transient network issue.
    pub is_network_error: bool,
    /// Whether the failure indicates an expired/revoked auth session.
    pub is_auth_expired: bool,
}

/// Normalized account summary returned by unified login.
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAccountSummary {
    /// Active module storage key (`"scan"` or `"buong_phong"`).
    pub module: String,
    /// Account email address.
    pub email: String,
    /// Human-readable display name.
    pub display_name: String,
    /// Human-readable role name.
    pub role_name: String,
    /// Machine role code.
    pub role_code: String,
    /// Active hotel ID.
    pub hotel_id: String,
    /// Active hotel display name.
    pub hotel_name: String,
}

/// Result returned by [`VietSageEngine::login_unified`].
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiLoginResult {
    /// Active module key (`"scan"` or `"buong_phong"`).
    pub active_module: String,
    /// Serialized JSON session to persist in Android secure storage.
    pub session_json: String,
    /// Normalized account summary for display in the app shell.
    pub account: FfiAccountSummary,
}

/// Result returned by [`VietSageEngine::check_for_update`].
#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiUpdateCheck {
    /// Currently installed semantic version string.
    pub current_version: String,
    /// Currently installed integer build number.
    pub current_build: i32,
    /// Whether a newer release is available.
    pub update_available: bool,
    /// Latest remote semantic version, if found.
    pub remote_version: Option<String>,
    /// Latest remote build number, if found.
    pub remote_build: Option<i32>,
    /// Release tag name, if found.
    pub tag_name: Option<String>,
    /// Direct APK download URL, if found.
    pub apk_url: Option<String>,
    /// Release changelog text, if found.
    pub changelog: Option<String>,
    /// Optional ISO-8601 publication timestamp.
    pub published_at: Option<String>,
}

fn parse_barcode_format(raw: &str) -> BarcodeFormat {
    match raw.trim().to_ascii_lowercase().as_str() {
        "qr" | "qr_code" | "qrcode" => BarcodeFormat::QrCode,
        "code128" | "code_128" => BarcodeFormat::Code128,
        "code39" | "code_39" => BarcodeFormat::Code39,
        "code93" | "code_93" => BarcodeFormat::Code93,
        "codabar" => BarcodeFormat::Codabar,
        "ean13" | "ean_13" => BarcodeFormat::Ean13,
        "ean8" | "ean_8" => BarcodeFormat::Ean8,
        "upca" | "upc_a" => BarcodeFormat::Upca,
        "upce" | "upc_e" => BarcodeFormat::Upce,
        "itf" => BarcodeFormat::Itf,
        "pdf417" | "pdf_417" => BarcodeFormat::Pdf417,
        "aztec" => BarcodeFormat::Aztec,
        "datamatrix" | "data_matrix" => BarcodeFormat::DataMatrix,
        _ => BarcodeFormat::Unknown,
    }
}

impl From<FfiBarcodeInput> for DetectedBarcode {
    fn from(input: FfiBarcodeInput) -> Self {
        Self {
            raw_bytes: input.raw_bytes,
            raw_value: input.raw_value,
            display_value: input.display_value,
            format: parse_barcode_format(&input.format),
        }
    }
}

impl From<ScanRecord> for FfiScanRecord {
    fn from(rec: ScanRecord) -> Self {
        Self {
            id: rec.id,
            document_type: rec.document_type.code().to_owned(),
            scan_source: rec.scan_source.code().to_owned(),
            document_number: rec.document_number,
            old_id_number: rec.old_id_number,
            full_name: rec.full_name,
            date_of_birth: rec.date_of_birth,
            gender: rec.gender,
            nationality: rec.nationality,
            issuing_country: rec.issuing_country,
            address: rec.address,
            issue_date: rec.issue_date,
            expiry_date: rec.expiry_date,
            note: rec.note,
            raw_data: rec.raw_data,
            scan_status: rec.scan_status.code().to_owned(),
            status_message: rec.status_message,
            image_path: rec.image_path,
            scanned_at_iso: rec.scanned_at.to_rfc3339(),
        }
    }
}

impl From<FfiScanRecord> for ScanRecord {
    fn from(rec: FfiScanRecord) -> Self {
        let scanned_at = DateTime::parse_from_rfc3339(rec.scanned_at_iso.trim())
            .map_or_else(|_| Utc::now(), |dt| dt.with_timezone(&Utc));

        Self {
            id: rec.id,
            document_type: DocumentType::from_code(Some(rec.document_type.as_str())),
            scan_source: ScanSource::from_code(Some(rec.scan_source.as_str())),
            document_number: rec.document_number,
            old_id_number: rec.old_id_number,
            full_name: rec.full_name,
            date_of_birth: rec.date_of_birth,
            gender: rec.gender,
            nationality: rec.nationality,
            issuing_country: rec.issuing_country,
            address: rec.address,
            issue_date: rec.issue_date,
            expiry_date: rec.expiry_date,
            note: rec.note,
            raw_data: rec.raw_data,
            scan_status: ScanStatus::from_code(Some(rec.scan_status.as_str())),
            status_message: rec.status_message,
            image_path: rec.image_path,
            scanned_at,
        }
    }
}

impl From<InsertScanResult> for FfiInsertResult {
    fn from(res: InsertScanResult) -> Self {
        Self {
            record: res.record.into(),
            is_duplicate_today: res.is_duplicate_today,
        }
    }
}

impl From<MobilePushResult> for FfiPushResult {
    fn from(res: MobilePushResult) -> Self {
        Self {
            transfer_id: res.transfer_id,
            delivered: res.delivered,
            delivered_count: res.delivered_count,
            target_label: res.target_label,
            target_context: res.target_context,
            reason: res.reason,
            guest_count: res.guest_count,
            missing_bca_fields: res.missing_bca_fields,
            error_code: res.error_code,
            error_message: res.error_message,
            retry_after_seconds: res.retry_after_seconds,
            is_network_error: res.is_network_error,
            is_auth_expired: res.is_auth_expired,
        }
    }
}

impl From<UnifiedAccountSummary> for FfiAccountSummary {
    fn from(summary: UnifiedAccountSummary) -> Self {
        Self {
            module: summary.module.storage_key().to_owned(),
            email: summary.email,
            display_name: summary.display_name,
            role_name: summary.role_name,
            role_code: summary.role_code,
            hotel_id: summary.hotel_id,
            hotel_name: summary.hotel_name,
        }
    }
}

impl From<UpdateCheckResult> for FfiUpdateCheck {
    fn from(res: UpdateCheckResult) -> Self {
        let current_build = i32::try_from(res.current_build).unwrap_or(i32::MAX);
        match res.remote_update {
            Some(info) => Self {
                current_version: res.current_version,
                current_build,
                update_available: res.update_available,
                remote_version: Some(info.version_name),
                remote_build: Some(i32::try_from(info.build_number).unwrap_or(i32::MAX)),
                tag_name: Some(info.tag_name),
                apk_url: Some(info.apk_url),
                changelog: Some(info.changelog),
                published_at: info.published_at,
            },
            None => Self {
                current_version: res.current_version,
                current_build,
                update_available: res.update_available,
                remote_version: None,
                remote_build: None,
                tag_name: None,
                apk_url: None,
                changelog: None,
                published_at: None,
            },
        }
    }
}

// ---------------------------------------------------------------------------
// Pure exported helper functions
// ---------------------------------------------------------------------------

/// Analyzes barcode and OCR detections from a camera frame or gallery image.
#[uniffi::export]
#[must_use]
pub fn ffi_analyze_detections(
    barcodes: Vec<FfiBarcodeInput>,
    ocr_lines: Vec<String>,
) -> Option<FfiScanRecord> {
    let detected: Vec<DetectedBarcode> = barcodes.into_iter().map(DetectedBarcode::from).collect();
    let ocr_text = ocr_lines.join("\n");
    let ocr_input = (!ocr_text.trim().is_empty()).then_some(OcrInput {
        full_text: ocr_text,
        lines: Vec::new(),
    });

    let result = analyze_detections(&detected, ocr_input.as_ref(), true, None);
    result.records.into_iter().next().map(FfiScanRecord::from)
}

/// Parses a Vietnam CCCD / VNeID / Passport QR code payload.
#[uniffi::export]
#[must_use]
pub fn ffi_parse_cccd_qr(raw: String) -> Option<FfiScanRecord> {
    parse_cccd_qr(&raw, None).record.map(FfiScanRecord::from)
}

/// Parses TD3 passport or TD1 CCCD MRZ text from OCR output.
#[uniffi::export]
#[must_use]
pub fn ffi_parse_mrz(raw: String) -> Option<FfiScanRecord> {
    parse_from_ocr_text(&raw, true, true, None)
        .map(sanitize_cccd_record_for_bca)
        .map(FfiScanRecord::from)
}

/// Matches a raw room QR payload against a JSON array of rooms and returns the matched room JSON.
#[uniffi::export]
#[must_use]
pub fn ffi_match_room_qr(raw_qr: String, rooms_json: String) -> Option<String> {
    let parsed: Value = serde_json::from_str(&rooms_json).ok()?;
    let room_items = parsed
        .as_array()
        .or_else(|| parsed.get("items").and_then(Value::as_array))
        .or_else(|| parsed.get("data").and_then(Value::as_array))?;

    let rooms: Vec<RoomModel> = room_items
        .iter()
        .filter(|v| v.is_object())
        .map(RoomModel::from_json_value)
        .collect();

    let matched = match_room_in_list(&raw_qr, &rooms)?;
    serde_json::to_string(matched).ok()
}

/// Extracts the trailing QR token segment from a room URL.
#[uniffi::export]
#[must_use]
pub fn ffi_extract_qr_token(raw_url: String) -> Option<String> {
    extract_qr_token_from_url(&raw_url)
}

/// Returns `true` if a room with the given status can be marked complete.
#[uniffi::export]
#[must_use]
pub fn ffi_can_complete_room(status: String) -> bool {
    let upper = status.trim().to_uppercase();
    can_complete(Some(upper.as_str()), None)
}

/// Returns the Vietnamese display label for a room status code.
#[uniffi::export]
#[must_use]
pub fn ffi_room_status_label(status: String) -> String {
    room_status_label(&status).to_owned()
}

/// Returns `true` if an email address hints at a housekeeping/service account.
#[uniffi::export]
#[must_use]
pub fn ffi_is_housekeeping_email_hint(email: String) -> bool {
    is_housekeeping_email_hint(&email)
}

/// Resolves the target app module (`"scan"` or `"buong_phong"`) from email, roles, and permissions.
#[uniffi::export]
#[must_use]
pub fn ffi_classify_module(email: String, roles: Vec<String>, permissions: Vec<String>) -> String {
    resolve_module_from_roles_and_permissions(&email, &roles, &permissions)
        .storage_key()
        .to_owned()
}

// ---------------------------------------------------------------------------
// Stateful VietSageEngine UniFFI Object
// ---------------------------------------------------------------------------

/// Stateful Rust engine holding the Tokio runtime, SQLite scan history database,
/// Scan & BuongPhong API clients, and GitHub auto-update client.
#[derive(uniffi::Object)]
pub struct VietSageEngine {
    runtime: tokio::runtime::Runtime,
    db: ScanDatabase,
    scan_store: Arc<MemorySessionStore>,
    scan_client: VietSageScanApiClient,
    bp_client: BuongPhongApiClient,
    update_client: AutoUpdateClient,
}

#[uniffi::export]
impl VietSageEngine {
    /// Creates a new [`VietSageEngine`] opening SQLite at `db_path` (or `":memory:"`)
    /// and targeting `base_url` (defaulting to `https://vietsage.com`).
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] if the Tokio runtime, SQLite database, or HTTP clients fail to initialize.
    #[uniffi::constructor]
    pub fn new(db_path: String, base_url: Option<String>) -> Result<Arc<Self>, FfiError> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|e| FfiError::Internal {
                detail: format!("failed to initialize async runtime: {e}"),
            })?;

        let db = if db_path.trim() == ":memory:" {
            ScanDatabase::open_in_memory()?
        } else {
            ScanDatabase::open(&db_path)?
        };

        let scan_store = Arc::new(MemorySessionStore::default());
        let store_dyn: Arc<dyn SessionStore> = scan_store.clone();
        let scan_client = VietSageScanApiClient::new(base_url.as_deref(), None, Some(store_dyn))?;
        let bp_client = BuongPhongApiClient::new(base_url.as_deref(), None)?;
        let update_client = AutoUpdateClient::new()?;

        Ok(Arc::new(Self {
            runtime,
            db,
            scan_store,
            scan_client,
            bp_client,
            update_client,
        }))
    }

    /// Unified login supporting `"auto"`, `"scan"`, and `"buong_phong"` / `"buongPhong"` modes.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on invalid mode, network errors, or rejected credentials.
    pub fn login_unified(
        &self,
        email: String,
        password: String,
        mode: String,
        preferred_hotel_id: Option<String>,
    ) -> Result<FfiLoginResult, FfiError> {
        let parsed_mode = if mode.trim().is_empty() {
            UnifiedLoginMode::Auto
        } else {
            UnifiedLoginMode::from_str(&mode)?
        };

        self.runtime.block_on(async {
            match parsed_mode {
                UnifiedLoginMode::Scan => {
                    self.login_scan_flow(&email, &password, preferred_hotel_id.as_deref())
                        .await
                }
                UnifiedLoginMode::BuongPhong => {
                    self.login_buongphong_flow(&email, &password, preferred_hotel_id.as_deref())
                        .await
                }
                UnifiedLoginMode::Auto => {
                    self.login_auto_flow(&email, &password, preferred_hotel_id.as_deref())
                        .await
                }
            }
        })
    }

    /// Restores a persisted Scan session JSON into the Scan API client and returns normalized JSON.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::InvalidInput`] if the JSON is malformed or missing tokens.
    pub fn restore_scan_session(&self, session_json: String) -> Result<String, FfiError> {
        let decoded: Value = serde_json::from_str(&session_json).map_err(|e| {
            FfiError::InvalidInput {
                reason: format!("invalid scan session JSON: {e}"),
            }
        })?;
        if !decoded.is_object() {
            return Err(FfiError::InvalidInput {
                reason: "scan session JSON must be an object".to_owned(),
            });
        }

        self.scan_store.write(SESSION_STORAGE_KEY, &session_json)?;
        let restored = self.runtime.block_on(self.scan_client.restore_session());
        let Some(session) = restored else {
            return Err(FfiError::InvalidInput {
                reason: "scan session is missing required access or refresh token".to_owned(),
            });
        };

        serde_json::to_string(&session.to_storage_json()).map_err(|e| FfiError::Internal {
            detail: e.to_string(),
        })
    }

    /// Restores a persisted BuongPhong `SessionCredentials` JSON into the BuongPhong API client.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::InvalidInput`] if `session_json` cannot be deserialized.
    pub fn restore_buongphong_session(&self, session_json: String) -> Result<(), FfiError> {
        let creds: SessionCredentials = serde_json::from_str(&session_json).map_err(|e| {
            FfiError::InvalidInput {
                reason: format!("invalid buongphong session JSON: {e}"),
            }
        })?;
        self.runtime.block_on(self.bp_client.set_credentials(creds));
        Ok(())
    }

    /// Logs out of both Scan and BuongPhong clients and clears local in-memory sessions.
    pub fn logout_all(&self) {
        self.runtime.block_on(async {
            self.scan_client.logout().await;
            let _ = self.bp_client.logout().await;
        });
    }

    /// Inserts a scan record into SQLite with daily deduplication.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::Internal`] on SQLite failure.
    pub fn scan_insert_record(
        &self,
        record: FfiScanRecord,
        log_duplicate: bool,
    ) -> Result<FfiInsertResult, FfiError> {
        let core_rec = ScanRecord::from(record);
        let result = self.db.insert_if_not_duplicate_today(
            &core_rec,
            log_duplicate,
            "Đã quét trùng trong ngày",
            &core_rec.image_path,
        )?;
        Ok(result.into())
    }

    /// Queries local scan history with optional search, status, date (`YYYY-MM-DD`), and pagination.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] if `date_iso` is invalid or SQLite fails.
    pub fn scan_get_history(
        &self,
        query: Option<String>,
        status: Option<String>,
        date_iso: Option<String>,
        limit: u32,
        offset: u32,
    ) -> Result<Vec<FfiScanRecord>, FfiError> {
        let scan_status = status
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("all"))
            .map(|s| ScanStatus::from_code(Some(&s.to_ascii_lowercase())));

        let (from_date, to_date_exclusive) = parse_optional_day_bounds(date_iso.as_deref())?;

        let filter = HistoryQuery {
            query: query.unwrap_or_default(),
            document_type: None,
            scan_status,
            from_date,
            to_date_exclusive,
        };

        let rows = self.db.get_all(&filter)?;
        let iter = rows.into_iter().skip(offset as usize);
        let paginated: Vec<FfiScanRecord> = if limit > 0 {
            iter.take(limit as usize).map(FfiScanRecord::from).collect()
        } else {
            iter.map(FfiScanRecord::from).collect()
        };
        Ok(paginated)
    }

    /// Returns the most recent `limit` scan records ordered newest-first.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::Internal`] on SQLite failure.
    pub fn scan_get_recent(&self, limit: u32) -> Result<Vec<FfiScanRecord>, FfiError> {
        let rows = self.db.get_recent(limit as usize)?;
        Ok(rows.into_iter().map(FfiScanRecord::from).collect())
    }

    /// Deletes a single scan record by primary key `id`.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::Internal`] on SQLite failure.
    pub fn scan_delete_record(&self, id: i64) -> Result<(), FfiError> {
        self.db.delete(id)?;
        Ok(())
    }

    /// Deletes all scan records from the local SQLite database.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::Internal`] on SQLite failure.
    pub fn scan_clear_all(&self) -> Result<(), FfiError> {
        self.db.delete_all()?;
        Ok(())
    }

    /// Pushes a single scan record to the desktop check-in receiver for `hotel_id`.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] if selecting the hotel fails.
    pub fn scan_push_record(
        &self,
        hotel_id: String,
        record: FfiScanRecord,
    ) -> Result<FfiPushResult, FfiError> {
        let core_rec = ScanRecord::from(record);
        self.runtime.block_on(async {
            if !hotel_id.trim().is_empty() {
                self.scan_client.select_hotel(hotel_id.trim()).await?;
            }
            let res = self.scan_client.push_scan_record(&core_rec, None).await;
            Ok(res.into())
        })
    }

    /// Pushes a batch of scan records to the desktop check-in receiver for `hotel_id`.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] if selecting the hotel fails.
    pub fn scan_push_batch(
        &self,
        hotel_id: String,
        records: Vec<FfiScanRecord>,
    ) -> Result<FfiPushResult, FfiError> {
        let core_recs: Vec<ScanRecord> = records.into_iter().map(ScanRecord::from).collect();
        self.runtime.block_on(async {
            if !hotel_id.trim().is_empty() {
                self.scan_client.select_hotel(hotel_id.trim()).await?;
            }
            let res = self.scan_client.push_batch_records(&core_recs).await;
            Ok(res.into())
        })
    }

    /// Fetches live mobile-intake status for `hotel_id` as a JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] if selecting the hotel or JSON serialization fails.
    pub fn scan_get_intake_status(&self, hotel_id: String) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            if !hotel_id.trim().is_empty() {
                self.scan_client.select_hotel(hotel_id.trim()).await?;
            }
            let status = self.scan_client.get_intake_status().await.unwrap_or_default();
            serde_json::to_string(&status).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Refreshes the scanner account context (hotels, roles, online status) and returns session JSON.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError::Api`] with 401 if the session is missing or expired.
    pub fn scan_sync_context(&self) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let Some(session) = self.scan_client.sync_context().await else {
                return Err(FfiError::Api {
                    status_code: Some(401),
                    error_code: Some("AUTH_EXPIRED".to_owned()),
                    detail: "Phiên đăng nhập đã hết hạn.".to_owned(),
                });
            };
            serde_json::to_string(&session.to_storage_json()).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Exports all scan history records to an `.xlsx` file at `output_path` (file or directory).
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on SQLite, Excel generation, or filesystem failure.
    pub fn scan_export_excel(&self, output_path: String) -> Result<String, FfiError> {
        let records = self.db.get_all(&HistoryQuery::default())?;
        let trimmed = output_path.trim();
        let path = Path::new(trimmed);

        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("xlsx"))
        {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(CoreError::Io)?;
            }
            let bytes = build_excel_bytes(&records)?;
            std::fs::write(path, bytes).map_err(CoreError::Io)?;
            return Ok(path.to_string_lossy().into_owned());
        }

        std::fs::create_dir_all(path).map_err(CoreError::Io)?;
        let saved = save_excel_file(&records, path)?;
        Ok(saved.to_string_lossy().into_owned())
    }

    /// Exports all scan history records to a UTF-8 BOM `.csv` file at `output_path` (file or directory).
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on SQLite or filesystem failure.
    pub fn scan_export_csv(&self, output_path: String) -> Result<String, FfiError> {
        let records = self.db.get_all(&HistoryQuery::default())?;
        let trimmed = output_path.trim();
        let path = Path::new(trimmed);

        if path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
        {
            if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(parent).map_err(CoreError::Io)?;
            }
            let content = build_csv_content(&records);
            std::fs::write(path, content.as_bytes()).map_err(CoreError::Io)?;
            return Ok(path.to_string_lossy().into_owned());
        }

        std::fs::create_dir_all(path).map_err(CoreError::Io)?;
        let saved = save_csv_file(&records, path)?;
        Ok(saved.to_string_lossy().into_owned())
    }

    /// Fetches hotel rooms for housekeeping as a JSON array string.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_get_rooms(
        &self,
        hotel_id: String,
        status_filter: Option<String>,
    ) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let rooms = self
                .bp_client
                .get_rooms(&hotel_id, status_filter.as_deref())
                .await?;
            serde_json::to_string(&rooms).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Looks up a housekeeping room by its QR code token and returns the room JSON.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_get_room_by_qr(&self, qr_code: String) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let room = self.bp_client.get_room_by_qr(&qr_code).await?;
            serde_json::to_string(&room).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Marks a room as ready (`PATCH /hotels/{hotelId}/rooms/{roomId}/ready`).
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_mark_room_ready(
        &self,
        hotel_id: String,
        room_id: String,
    ) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let ok = self
                .bp_client
                .mark_room_ready(&hotel_id, &room_id, None)
                .await?;
            Ok(json!({ "ok": ok }).to_string())
        })
    }

    /// Requests a room re-clean (`POST /hotels/{hotelId}/rooms/{roomId}/re-clean`).
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_reclean_room(
        &self,
        hotel_id: String,
        room_id: String,
        reason: Option<String>,
    ) -> Result<String, FfiError> {
        let _ = reason;
        self.runtime.block_on(async {
            let ok = self.bp_client.re_clean_room(&hotel_id, &room_id).await?;
            Ok(json!({ "ok": ok }).to_string())
        })
    }

    /// Fetches housekeeping tasks for a hotel (and optional room) as a JSON array string.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_get_tasks(
        &self,
        hotel_id: String,
        room_id: Option<String>,
    ) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let tasks = self
                .bp_client
                .get_tasks_by_room(&hotel_id, room_id.as_deref().unwrap_or_default())
                .await?;
            serde_json::to_string(&tasks).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Executes a housekeeping task action (`claim`, `start`, `block`, `complete`, `reopen`).
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_task_action(
        &self,
        hotel_id: String,
        task_id: String,
        action: String,
    ) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let val = self
                .bp_client
                .mutate_task(&hotel_id, &task_id, &action, None)
                .await?;
            serde_json::to_string(&val).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Fetches a single-use Socket.IO realtime ticket and returns connection config JSON.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_get_realtime_config(&self, hotel_id: String) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let cfg = self.bp_client.build_realtime_config(&hotel_id).await?;
            serde_json::to_string(&cfg).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Fetches the current housekeeping user profile as a JSON string.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on API or network failure.
    pub fn bp_get_profile(&self) -> Result<String, FfiError> {
        self.runtime.block_on(async {
            let profile = self.bp_client.fetch_user_profile().await?;
            serde_json::to_string(&profile).map_err(|e| FfiError::Internal {
                detail: e.to_string(),
            })
        })
    }

    /// Checks GitHub Releases (`update.json` + API fallback) for a newer Android APK build.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on network or JSON parsing failure.
    pub fn check_for_update(
        &self,
        current_version: String,
        current_build: i32,
    ) -> Result<FfiUpdateCheck, FfiError> {
        let build = u64::try_from(current_build).unwrap_or(0);
        self.runtime.block_on(async {
            let res = self
                .update_client
                .check_for_update(&current_version, build)
                .await?;
            Ok(res.into())
        })
    }

    /// Downloads an APK from `apk_url` into `dest_dir` and returns the local APK file path.
    ///
    /// # Errors
    ///
    /// Returns [`FfiError`] on invalid URL, HTTP error, or filesystem failure.
    pub fn download_apk(
        &self,
        apk_url: String,
        build_number: i32,
        dest_dir: String,
    ) -> Result<String, FfiError> {
        let build = u64::try_from(build_number).unwrap_or(0);
        self.runtime.block_on(async {
            let path = self
                .update_client
                .download_apk_to_file(&apk_url, &dest_dir, build, |_, _| {})
                .await?;
            Ok(path.to_string_lossy().into_owned())
        })
    }
}

impl VietSageEngine {
    async fn login_scan_flow(
        &self,
        email: &str,
        password: &str,
        preferred_hotel_id: Option<&str>,
    ) -> Result<FfiLoginResult, FfiError> {
        let mut session = self.scan_client.login(email, password).await?;
        if let Some(hid) = preferred_hotel_id.map(str::trim).filter(|s| !s.is_empty()) {
            let _ = self.scan_client.select_hotel(hid).await;
            if let Some(updated) = self.scan_client.current_session().await {
                session = updated;
            }
        }
        self.bp_client
            .set_credentials(SessionCredentials::default())
            .await;

        build_scan_login_result(&session)
    }

    async fn login_buongphong_flow(
        &self,
        email: &str,
        password: &str,
        preferred_hotel_id: Option<&str>,
    ) -> Result<FfiLoginResult, FfiError> {
        let req = LoginRequest::new(email, password, preferred_hotel_id.unwrap_or_default());
        let auth = self.bp_client.login(&req).await?;
        let creds = self.bp_client.credentials().await;
        self.scan_client.clear_local_session().await;

        let session_json = serde_json::to_string(&creds).map_err(|e| FfiError::Internal {
            detail: e.to_string(),
        })?;
        let account = UnifiedAccountSummary {
            module: AppModule::BuongPhong,
            email: if creds.email.is_empty() {
                email.trim().to_owned()
            } else {
                creds.email
            },
            display_name: auth.staff_name,
            role_name: auth.staff_role,
            role_code: String::new(),
            hotel_id: if auth.hotel_id.is_empty() {
                creds.hotel_id
            } else {
                auth.hotel_id
            },
            hotel_name: if auth.hotel_name.is_empty() {
                creds.hotel_name
            } else {
                auth.hotel_name
            },
        };

        Ok(FfiLoginResult {
            active_module: AppModule::BuongPhong.storage_key().to_owned(),
            session_json,
            account: account.into(),
        })
    }

    async fn login_auto_flow(
        &self,
        email: &str,
        password: &str,
        preferred_hotel_id: Option<&str>,
    ) -> Result<FfiLoginResult, FfiError> {
        if is_housekeeping_email_hint(email) {
            match self
                .login_buongphong_flow(email, password, preferred_hotel_id)
                .await
            {
                Ok(bp_res) => {
                    let is_pure_reception = is_reception_or_scanner_role(
                        &bp_res.account.role_code,
                        &bp_res.account.role_name,
                    ) && !is_housekeeping_or_service_role(
                        &bp_res.account.role_code,
                        &bp_res.account.role_name,
                    );
                    if is_pure_reception
                        && let Ok(scan_res) = self
                            .login_scan_flow(email, password, preferred_hotel_id)
                            .await
                    {
                        return Ok(scan_res);
                    }
                    return Ok(bp_res);
                }
                Err(bp_err) => {
                    if let Ok(scan_res) = self
                        .login_scan_flow(email, password, preferred_hotel_id)
                        .await
                    {
                        return Ok(scan_res);
                    }
                    return Err(bp_err);
                }
            }
        }

        match self
            .login_scan_flow(email, password, preferred_hotel_id)
            .await
        {
            Ok(scan_res) => {
                let is_pure_housekeeping = is_housekeeping_or_service_role(
                    &scan_res.account.role_code,
                    &scan_res.account.role_name,
                ) && !is_reception_or_scanner_role(
                    &scan_res.account.role_code,
                    &scan_res.account.role_name,
                );
                if is_pure_housekeeping
                    && let Ok(bp_res) = self
                        .login_buongphong_flow(email, password, preferred_hotel_id)
                        .await
                {
                    return Ok(bp_res);
                }
                Ok(scan_res)
            }
            Err(scan_err) => {
                if let Ok(bp_res) = self
                    .login_buongphong_flow(email, password, preferred_hotel_id)
                    .await
                {
                    return Ok(bp_res);
                }
                Err(scan_err)
            }
        }
    }
}

fn build_scan_login_result(session: &AuthSession) -> Result<FfiLoginResult, FfiError> {
    let session_json = serde_json::to_string(&session.to_storage_json()).map_err(|e| {
        FfiError::Internal {
            detail: e.to_string(),
        }
    })?;
    let selected_hotel = session.selected_hotel();
    let account = UnifiedAccountSummary {
        module: AppModule::Scan,
        email: session.email.clone(),
        display_name: session.full_name.clone(),
        role_name: session.role_name.clone(),
        role_code: session.role_code.clone(),
        hotel_id: selected_hotel.map_or_else(String::new, |h| h.id.clone()),
        hotel_name: selected_hotel.map_or_else(String::new, |h| h.name.clone()),
    };

    Ok(FfiLoginResult {
        active_module: AppModule::Scan.storage_key().to_owned(),
        session_json,
        account: account.into(),
    })
}

type DateBounds = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

fn parse_optional_day_bounds(date_iso: Option<&str>) -> Result<DateBounds, FfiError> {
    let Some(raw) = date_iso.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok((None, None));
    };

    let day_str = raw.get(..10).unwrap_or(raw);
    let date = NaiveDate::parse_from_str(day_str, "%Y-%m-%d").map_err(|e| {
        FfiError::InvalidInput {
            reason: format!("invalid date_iso '{raw}' (expected YYYY-MM-DD): {e}"),
        }
    })?;

    let start = date
        .and_hms_opt(0, 0, 0)
        .map(|dt| Utc.from_utc_datetime(&dt))
        .ok_or_else(|| FfiError::InvalidInput {
            reason: format!("invalid date_iso '{raw}'"),
        })?;
    let end = start + Duration::days(1);
    Ok((Some(start), Some(end)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_pure_helpers_work_for_cccd_room_and_module_classification() {
        let qr = "079200012345|025123456|NGUYEN VAN A|15052000|Nam|123 Le Loi, Quan 1, TP HCM|10012022";
        let rec = ffi_parse_cccd_qr(qr.to_owned());
        assert!(rec.is_some());
        let Some(rec) = rec else {
            return;
        };
        assert_eq!(rec.document_number, "079200012345");
        assert_eq!(rec.full_name, "NGUYEN VAN A");

        assert!(ffi_can_complete_room("PROCESSING".to_owned()));
        assert!(!ffi_can_complete_room("AVAILABLE".to_owned()));
        assert_eq!(ffi_room_status_label("PROCESSING".to_owned()), "Đang dọn");
        assert!(ffi_is_housekeeping_email_hint(
            "buongphong1@hotel.vn".to_owned()
        ));
        assert_eq!(
            ffi_classify_module(
                "lan@hotel.vn".to_owned(),
                vec!["HOUSEKEEPING".to_owned()],
                vec![]
            ),
            "buong_phong"
        );
        assert_eq!(
            ffi_extract_qr_token("https://vietsage.com/g/abc123".to_owned()),
            Some("abc123".to_owned())
        );

        let rooms_json = json!([
            { "id": "r1", "roomNumber": "305", "status": "DIRTY" }
        ])
        .to_string();
        let matched = ffi_match_room_qr("Phòng 305".to_owned(), rooms_json);
        assert!(matched.is_some());
    }

    #[test]
    fn engine_in_memory_sqlite_insert_history_and_delete_work() {
        let engine = VietSageEngine::new(":memory:".to_owned(), None);
        let Ok(engine) = engine else {
            panic!("expected engine initialization to succeed");
        };

        let qr = "079200012345|025123456|NGUYEN VAN A|15052000|Nam|123 Le Loi|10012022";
        let Some(rec) = ffi_parse_cccd_qr(qr.to_owned()) else {
            panic!("expected CCCD QR record");
        };

        let inserted = engine.scan_insert_record(rec.clone(), false);
        let Ok(inserted) = inserted else {
            panic!("expected insert to succeed");
        };
        assert!(!inserted.is_duplicate_today);
        assert!(inserted.record.id.is_some());

        let dup = engine.scan_insert_record(rec, false);
        let Ok(dup) = dup else {
            panic!("expected duplicate check to succeed");
        };
        assert!(dup.is_duplicate_today);

        let recent = engine.scan_get_recent(10);
        let Ok(recent) = recent else {
            panic!("expected get_recent to succeed");
        };
        assert_eq!(recent.len(), 1);

        if let Some(id) = inserted.record.id {
            assert!(engine.scan_delete_record(id).is_ok());
        }
        assert_eq!(engine.scan_get_recent(10).map(|v| v.len()).ok(), Some(0));
    }
}
