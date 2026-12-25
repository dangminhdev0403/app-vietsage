//! Async HTTP client for VietSage Mobile Intake & Scanner Account Auth.
//!
//! Implements the Mobile Intake contract:
//! - `POST /api/auth/scanner/account/login`
//! - `POST /api/auth/scanner/account/refresh` (rotating refresh token + `Idempotency-Key`)
//! - `GET  /api/auth/scanner/account/context`
//! - `DELETE /api/auth/scanner/account`
//! - `POST /api/mobile-intake/hotels/{hotelId}/push`
//! - `GET  /api/mobile-intake/hotels/{hotelId}/status`

use std::collections::HashSet;
use std::sync::{Arc, RwLock as StdRwLock};
use std::time::Duration;

use chrono::Utc;
use reqwest::{Client, Response, Url};
use serde_json::{Map, Value, json};
use tokio::sync::{Mutex, RwLock};
use uuid::Uuid;

use crate::config::{DEFAULT_BASE_URL, normalize_base_url};
use crate::error::{CoreError, CoreResult};
use crate::scan::model::{
    AuthSession, DEFAULT_DEVICE_NAME, DocumentType, HotelInfo, MobileIntakeStatus,
    MobilePushResult, ScanRecord, ScanSource,
};
use crate::scan::parsers::cccd_qr::validate_cccd_for_bca;

/// Storage key used when persisting the scanner auth session.
pub const SESSION_STORAGE_KEY: &str = "vietsage_scanner_auth_session_v1";

const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const LOGOUT_TIMEOUT: Duration = Duration::from_secs(8);

/// Pluggable persistence backend for storing the serialized [`AuthSession`]
/// (e.g., Android EncryptedSharedPreferences / Keystore on mobile, or in-memory in tests).
pub trait SessionStore: Send + Sync {
    /// Reads the stored string value for `key`, if present.
    fn read(&self, key: &str) -> CoreResult<Option<String>>;
    /// Writes `value` under `key`.
    fn write(&self, key: &str, value: &str) -> CoreResult<()>;
    /// Deletes the entry for `key`.
    fn delete(&self, key: &str) -> CoreResult<()>;
}

/// Thread-safe in-memory [`SessionStore`] implementation (default when no OS store is supplied).
#[derive(Debug, Default)]
pub struct MemorySessionStore {
    inner: StdRwLock<std::collections::HashMap<String, String>>,
}

impl SessionStore for MemorySessionStore {
    fn read(&self, key: &str) -> CoreResult<Option<String>> {
        let guard = self.inner.read().map_err(|_| CoreError::InvalidInput {
            reason: "session store lock poisoned".to_owned(),
        })?;
        Ok(guard.get(key).cloned())
    }

    fn write(&self, key: &str, value: &str) -> CoreResult<()> {
        let mut guard = self.inner.write().map_err(|_| CoreError::InvalidInput {
            reason: "session store lock poisoned".to_owned(),
        })?;
        guard.insert(key.to_owned(), value.to_owned());
        Ok(())
    }

    fn delete(&self, key: &str) -> CoreResult<()> {
        let mut guard = self.inner.write().map_err(|_| CoreError::InvalidInput {
            reason: "session store lock poisoned".to_owned(),
        })?;
        guard.remove(key);
        Ok(())
    }
}

/// Async HTTP client for VietSage scanner authentication and mobile intake push.
pub struct VietSageScanApiClient {
    base_url: String,
    device_name: String,
    client: Client,
    store: Arc<dyn SessionStore>,
    session: RwLock<Option<AuthSession>>,
    refresh_lock: Mutex<()>,
}

impl VietSageScanApiClient {
    /// Creates a new [`VietSageScanApiClient`] with normalized HTTPS `base_url`
    /// and an optional custom [`SessionStore`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InsecureApiUrl`] if `base_url` uses `http://`, or
    /// [`CoreError::Network`] if the underlying `reqwest::Client` cannot be built.
    pub fn new(
        base_url: Option<&str>,
        device_name: Option<&str>,
        store: Option<Arc<dyn SessionStore>>,
    ) -> CoreResult<Self> {
        let normalized = normalize_base_url(base_url.or(Some(DEFAULT_BASE_URL)))?;
        let client = Client::builder().timeout(REQUEST_TIMEOUT).build()?;
        let resolved_device = device_name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_DEVICE_NAME)
            .to_owned();

        Ok(Self {
            base_url: normalized,
            device_name: resolved_device,
            client,
            store: store.unwrap_or_else(|| Arc::new(MemorySessionStore::default())),
            session: RwLock::new(None),
            refresh_lock: Mutex::new(()),
        })
    }

    /// Returns the normalized HTTPS API origin used by this client.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Returns a snapshot of the currently active [`AuthSession`], if any.
    pub async fn current_session(&self) -> Option<AuthSession> {
        self.session.read().await.clone()
    }

    /// Returns `true` when an authenticated session with a non-empty access token is loaded.
    pub async fn is_logged_in(&self) -> bool {
        self.session
            .read()
            .await
            .as_ref()
            .is_some_and(|s| !s.access_token.is_empty())
    }

    /// Restores a previously persisted [`AuthSession`] from the configured [`SessionStore`].
    pub async fn restore_session(&self) -> Option<AuthSession> {
        let raw = match self.store.read(SESSION_STORAGE_KEY) {
            Ok(Some(v)) if !v.trim().is_empty() => v,
            _ => {
                *self.session.write().await = None;
                return None;
            }
        };

        let Ok(decoded) = serde_json::from_str::<Value>(&raw) else {
            self.clear_local_session().await;
            return None;
        };
        if !decoded.is_object() {
            self.clear_local_session().await;
            return None;
        }

        let session = AuthSession::from_storage_json(&decoded);
        if session.access_token.is_empty() || session.refresh_token.is_empty() {
            self.clear_local_session().await;
            return None;
        }

        *self.session.write().await = Some(session.clone());
        Some(session)
    }

    /// Clears the in-memory session and removes it from persistent storage.
    pub async fn clear_local_session(&self) {
        *self.session.write().await = None;
        let _ = self.store.delete(SESSION_STORAGE_KEY);
    }

    async fn save_session(&self, session: &AuthSession) -> CoreResult<()> {
        *self.session.write().await = Some(session.clone());
        let serialized = serde_json::to_string(&session.to_storage_json())?;
        self.store.write(SESSION_STORAGE_KEY, &serialized)?;
        Ok(())
    }

    /// `POST /api/auth/scanner/account/login`
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Network`] on connectivity/timeout failures or
    /// [`CoreError::Api`] when credentials are rejected or the response lacks tokens.
    pub async fn login(&self, email: &str, password: &str) -> CoreResult<AuthSession> {
        let url = format!("{}/api/auth/scanner/account/login", self.base_url);
        let res = self
            .client
            .post(&url)
            .json(&json!({
                "email": email.trim(),
                "password": password,
            }))
            .send()
            .await
            .map_err(map_login_transport_error)?;

        let status = res.status().as_u16();
        let body = decode_response_json(res).await;

        if status >= 400 {
            let error_code = extract_error_code(&body);
            let server_message = extract_error_message(&body);
            let message = match status {
                401 => server_message
                    .unwrap_or_else(|| "Email hoặc mật khẩu không chính xác.".to_owned()),
                403 => server_message.unwrap_or_else(|| {
                    "Tài khoản này không có quyền quét giấy tờ check-in khách sạn.".to_owned()
                }),
                429 => server_message.unwrap_or_else(|| {
                    "Bạn thử đăng nhập quá nhiều lần. Vui lòng đợi một chút rồi thử lại."
                        .to_owned()
                }),
                _ => server_message
                    .unwrap_or_else(|| format!("Đăng nhập thất bại (HTTP {status}).")),
            };
            return Err(CoreError::Api {
                status_code: Some(status),
                error_code,
                message,
            });
        }

        let previous = self.current_session().await;
        let session = AuthSession::from_login_response(
            &body,
            previous.as_ref().and_then(|s| s.selected_hotel_id.as_deref()),
            previous.as_ref().map_or("SELF", |s| s.scope.as_str()),
            &self.device_name,
        );

        if session.access_token.is_empty() || session.refresh_token.is_empty() {
            return Err(CoreError::Api {
                status_code: Some(status),
                error_code: None,
                message: "Phản hồi đăng nhập không hợp lệ (thiếu token).".to_owned(),
            });
        }

        self.save_session(&session).await?;
        Ok(session)
    }

    /// `POST /api/auth/scanner/account/refresh`
    ///
    /// Serialized via an internal async mutex so concurrent callers never rotate
    /// the same refresh token twice. Attaches a fresh RFC-4122 UUID v4
    /// `Idempotency-Key` header and retries once on transient network errors.
    pub async fn refresh_session(&self) -> Option<AuthSession> {
        self.refresh_session_inner(None).await
    }

    async fn refresh_session_inner(&self, failed_access_token: Option<&str>) -> Option<AuthSession> {
        let _guard = self.refresh_lock.lock().await;
        let session = self.current_session().await?;
        if session.refresh_token.is_empty() {
            return None;
        }

        // If another concurrent caller already rotated the token while we waited,
        // reuse the fresh session instead of rotating again.
        if let Some(failed) = failed_access_token
            && session.access_token != failed
            && !session.access_token.is_empty()
        {
            return Some(session);
        }

        let idempotency_key = Uuid::new_v4().to_string();
        let url = format!("{}/api/auth/scanner/account/refresh", self.base_url);

        let mut response: Option<Response> = None;
        for attempt in 0..2 {
            match self
                .client
                .post(&url)
                .header("Idempotency-Key", &idempotency_key)
                .json(&json!({
                    "refreshToken": session.refresh_token,
                    "idempotencyKey": idempotency_key,
                }))
                .send()
                .await
            {
                Ok(res) => {
                    response = Some(res);
                    break;
                }
                Err(_) if attempt == 0 => continue,
                Err(_) => return None,
            }
        }

        let res = response?;
        let status = res.status().as_u16();
        if status == 401 || status == 403 {
            self.clear_local_session().await;
            return None;
        }
        if status >= 400 {
            return None;
        }

        let body = decode_response_json(res).await;
        let new_access = crate::scan::model::json_to_string(body.get("accessToken"));
        let new_refresh = crate::scan::model::json_to_string(body.get("refreshToken"));
        if new_access.is_empty() || new_refresh.is_empty() {
            return None;
        }

        let parsed_expires = crate::scan::model::parse_i64(body.get("accessTokenExpiresAt"));
        let new_email = crate::scan::model::json_to_string(body.get("email"));

        let mut updated = session;
        updated.access_token = new_access;
        updated.refresh_token = new_refresh;
        if parsed_expires > 0 {
            updated.access_token_expires_at = parsed_expires;
        }
        if !new_email.is_empty() {
            updated.email = new_email;
        }

        if self.save_session(&updated).await.is_err() {
            return None;
        }
        Some(updated)
    }

    async fn ensure_fresh_session(&self) -> Option<AuthSession> {
        let session = self.current_session().await?;
        if session.needs_proactive_refresh(Utc::now()) {
            let refreshed = self.refresh_session().await;
            return refreshed.or(self.current_session().await);
        }
        Some(session)
    }

    /// `GET /api/auth/scanner/account/context`
    pub async fn sync_context(&self) -> Option<AuthSession> {
        let mut session = self.ensure_fresh_session().await?;
        let url = format!("{}/api/auth/scanner/account/context", self.base_url);

        let mut res = match self
            .client
            .get(&url)
            .bearer_auth(&session.access_token)
            .send()
            .await
        {
            Ok(r) => r,
            Err(_) => return self.current_session().await,
        };

        if res.status().as_u16() == 401 {
            let refreshed = self.refresh_session_inner(Some(&session.access_token)).await?;
            session = refreshed;
            res = match self
                .client
                .get(&url)
                .bearer_auth(&session.access_token)
                .send()
                .await
            {
                Ok(r) => r,
                Err(_) => return self.current_session().await,
            };
            if res.status().as_u16() == 401 {
                self.clear_local_session().await;
                return None;
            }
        }

        if res.status().as_u16() >= 400 {
            return self.current_session().await;
        }

        let body = decode_response_json(res).await;
        let hotels: Vec<HotelInfo> = body
            .get("hotels")
            .and_then(Value::as_array)
            .map(|arr| arr.iter().filter_map(HotelInfo::from_json_value).collect())
            .unwrap_or_default();

        let next_hotel_id = session
            .selected_hotel_id
            .as_deref()
            .filter(|id| hotels.iter().any(|h| h.id == *id))
            .map(str::to_owned)
            .or_else(|| hotels.first().map(|h| h.id.clone()));

        let mut updated = session;
        update_if_non_empty(&mut updated.user_id, body.get("userId"));
        update_if_non_empty(&mut updated.session_id, body.get("sessionId"));
        update_if_non_empty(&mut updated.email, body.get("email"));
        update_if_non_empty(&mut updated.full_name, body.get("fullName"));
        update_if_non_empty(&mut updated.role_code, body.get("roleCode"));
        update_if_non_empty(&mut updated.role_name, body.get("roleName"));
        if !hotels.is_empty() {
            updated.hotels = hotels;
        }
        updated.selected_hotel_id = next_hotel_id;

        let _ = self.save_session(&updated).await;
        Some(updated)
    }

    /// Updates the selected hotel locally and persists it.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if persisting the updated session fails.
    pub async fn select_hotel(&self, hotel_id: &str) -> CoreResult<()> {
        let Some(mut session) = self.current_session().await else {
            return Ok(());
        };
        if !session.hotels.iter().any(|h| h.id == hotel_id) {
            return Ok(());
        }
        session.selected_hotel_id = Some(hotel_id.to_owned());
        self.save_session(&session).await
    }

    /// Toggles `"SELF"` vs `"HOTEL_DESK"` push scope and persists it.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] if persisting the updated session fails.
    pub async fn set_scope(&self, scope: &str) -> CoreResult<()> {
        let Some(mut session) = self.current_session().await else {
            return Ok(());
        };
        session.scope = if scope == "HOTEL_DESK" {
            "HOTEL_DESK".to_owned()
        } else {
            "SELF".to_owned()
        };
        self.save_session(&session).await
    }

    /// `DELETE /api/auth/scanner/account`
    ///
    /// Revokes only the mobile app session (never logs out desktop browser sessions)
    /// and always clears the local persisted session.
    pub async fn logout(&self) {
        if let Some(session) = self.current_session().await
            && !session.access_token.is_empty()
        {
            let url = format!("{}/api/auth/scanner/account", self.base_url);
            let _ = self
                .client
                .delete(&url)
                .timeout(LOGOUT_TIMEOUT)
                .bearer_auth(&session.access_token)
                .send()
                .await;
        }
        self.clear_local_session().await;
    }

    /// `GET /api/mobile-intake/hotels/{hotelId}/status`
    pub async fn get_intake_status(&self) -> Option<MobileIntakeStatus> {
        let mut session = self.ensure_fresh_session().await?;
        let hotel_id = session.effective_hotel_id()?.to_owned();
        let url = self.build_hotel_endpoint_url(&hotel_id, "status").ok()?;

        let mut res = self
            .client
            .get(url.clone())
            .bearer_auth(&session.access_token)
            .send()
            .await
            .ok()?;

        if res.status().as_u16() == 401 {
            let refreshed = self.refresh_session_inner(Some(&session.access_token)).await?;
            session = refreshed;
            res = self
                .client
                .get(url)
                .bearer_auth(&session.access_token)
                .send()
                .await
                .ok()?;
        }

        if res.status().as_u16() >= 400 {
            return None;
        }

        let body = decode_response_json(res).await;
        Some(MobileIntakeStatus::from_json_value(&body))
    }

    /// Builds the permissive `guest` JSON object from a local [`ScanRecord`].
    #[must_use]
    pub fn build_guest_payload(record: &ScanRecord) -> Map<String, Value> {
        let document_kind = match record.document_type {
            DocumentType::Cccd => "cccd",
            DocumentType::Passport => "passport",
            DocumentType::Barcode => "other",
        };

        let mut guest = Map::new();
        let trusted_cccd = record.document_type != DocumentType::Cccd
            || validate_cccd_for_bca(record);
        guest.insert(
            "documentKind".to_owned(),
            Value::String(document_kind.to_owned()),
        );
        insert_trimmed(&mut guest, "displayName", &record.full_name);
        if trusted_cccd {
            insert_trimmed(&mut guest, "identityNumber", &record.document_number);
        }
        insert_trimmed(&mut guest, "dateOfBirth", &record.date_of_birth);
        insert_trimmed(&mut guest, "gender", &record.gender);
        insert_trimmed(&mut guest, "nationality", &record.nationality);
        insert_trimmed(&mut guest, "residencePlace", &record.address);
        insert_trimmed(&mut guest, "identityIssueDate", &record.issue_date);
        insert_trimmed(&mut guest, "identityExpiryDate", &record.expiry_date);
        guest
    }

    /// Returns `true` when `raw_data` should be attached as `rawQr` in push payloads.
    #[must_use]
    pub fn should_attach_raw_qr(record: &ScanRecord) -> bool {
        if record.raw_data.trim().is_empty() || record.raw_data.len() > 4096 {
            return false;
        }
        let trusted_cccd = record.document_type != DocumentType::Cccd
            || validate_cccd_for_bca(record);
        trusted_cccd
            && (matches!(
                record.scan_source,
                ScanSource::CccdQr | ScanSource::CccdMrz | ScanSource::PassportMrz
            ) || record.document_type == DocumentType::Cccd)
    }

    /// `POST /api/mobile-intake/hotels/{hotelId}/push` for a single scanned record.
    pub async fn push_scan_record(
        &self,
        record: &ScanRecord,
        transfer_id: Option<&str>,
    ) -> MobilePushResult {
        let guest = Self::build_guest_payload(record);
        let raw_qr = Self::should_attach_raw_qr(record).then(|| record.raw_data.trim().to_owned());

        if guest.is_empty() && raw_qr.as_deref().is_none_or(str::is_empty) {
            return MobilePushResult {
                error_code: Some("MOBILE_INTAKE_EMPTY_PAYLOAD".to_owned()),
                error_message: Some("Không có dữ liệu giấy tờ để gửi lên máy tính.".to_owned()),
                ..MobilePushResult::default()
            };
        }

        let resolved_transfer_id = transfer_id
            .filter(|id| !id.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| Uuid::new_v4().to_string());

        let mut payload = Map::new();
        payload.insert("transferId".to_owned(), Value::String(resolved_transfer_id));
        payload.insert(
            "capturedAt".to_owned(),
            Value::String(record.scanned_at.to_rfc3339()),
        );
        if let Some(qr) = raw_qr.filter(|q| !q.is_empty()) {
            payload.insert("rawQr".to_owned(), Value::String(qr));
        }
        payload.insert("guest".to_owned(), Value::Object(guest));

        self.send_push_payload(payload).await
    }

    /// `POST /api/mobile-intake/hotels/{hotelId}/push` for batch records (`items[]`,
    /// chunked in groups of 20 per API limit).
    pub async fn push_batch_records(&self, records: &[ScanRecord]) -> MobilePushResult {
        let valid: Vec<&ScanRecord> = records
            .iter()
            .filter(|r| {
                r.document_type != DocumentType::Barcode || !r.document_number.trim().is_empty()
            })
            .collect();

        if valid.is_empty() {
            return MobilePushResult {
                error_code: Some("MOBILE_INTAKE_EMPTY_PAYLOAD".to_owned()),
                error_message: Some("Chưa có dữ liệu hợp lệ để gửi lên máy tính.".to_owned()),
                ..MobilePushResult::default()
            };
        }

        let mut total_delivered = 0_i64;
        let mut total_guests = 0_i64;
        let mut last_target_label: Option<String> = None;
        let mut last_target_context: Option<String> = None;
        let mut last_reason: Option<String> = None;
        let mut missing_bca_set = HashSet::new();
        let mut missing_bca_ordered = Vec::new();
        let mut last_transfer_id = String::new();

        for chunk in valid.chunks(20) {
            let items: Vec<Value> = chunk
                .iter()
                .map(|r| {
                    let mut item = Map::new();
                    if Self::should_attach_raw_qr(r) {
                        let qr = r.raw_data.trim();
                        if !qr.is_empty() {
                            item.insert("rawQr".to_owned(), Value::String(qr.to_owned()));
                        }
                    }
                    item.insert("guest".to_owned(), Value::Object(Self::build_guest_payload(r)));
                    Value::Object(item)
                })
                .collect();

            let mut payload = Map::new();
            payload.insert("transferId".to_owned(), Value::String(Uuid::new_v4().to_string()));
            payload.insert("capturedAt".to_owned(), Value::String(Utc::now().to_rfc3339()));
            payload.insert("items".to_owned(), Value::Array(items));

            let res = self.send_push_payload(payload).await;
            if res.has_error() || res.is_auth_expired {
                return res;
            }

            last_transfer_id = res.transfer_id;
            total_delivered += res.delivered_count;
            total_guests += res.guest_count;
            if let Some(label) = res.target_label.filter(|s| !s.is_empty()) {
                last_target_label = Some(label);
            }
            if let Some(ctx) = res.target_context.filter(|s| !s.is_empty()) {
                last_target_context = Some(ctx);
            }
            if res.reason.is_some() {
                last_reason = res.reason;
            }
            for field in res.missing_bca_fields {
                if missing_bca_set.insert(field.clone()) {
                    missing_bca_ordered.push(field);
                }
            }
        }

        MobilePushResult {
            transfer_id: last_transfer_id,
            delivered: total_delivered > 0,
            delivered_count: total_delivered,
            target_label: last_target_label,
            target_context: last_target_context,
            reason: if total_delivered > 0 {
                None
            } else {
                last_reason
            },
            guest_count: total_guests,
            missing_bca_fields: missing_bca_ordered,
            ..MobilePushResult::default()
        }
    }

    async fn send_push_payload(&self, mut payload_body: Map<String, Value>) -> MobilePushResult {
        let Some(mut session) = self.ensure_fresh_session().await else {
            return auth_expired_result();
        };

        let mut hotel_id = session.effective_hotel_id().map(str::to_owned);
        if hotel_id.as_deref().is_none_or(str::is_empty)
            && let Some(synced) = self.sync_context().await
        {
            hotel_id = synced.effective_hotel_id().map(str::to_owned);
            session = synced;
        }
        let Some(hotel_id) = hotel_id.filter(|h| !h.is_empty()) else {
            return MobilePushResult {
                error_code: Some("FORBIDDEN".to_owned()),
                error_message: Some(
                    "Tài khoản chưa được gắn khách sạn nào để đẩy dữ liệu Check-in.".to_owned(),
                ),
                ..MobilePushResult::default()
            };
        };

        payload_body.insert("scope".to_owned(), Value::String(session.scope.clone()));
        payload_body.insert(
            "deviceName".to_owned(),
            Value::String(session.device_name.clone()),
        );
        let body_value = Value::Object(payload_body);

        let url = match self.build_hotel_endpoint_url(&hotel_id, "push") {
            Ok(u) => u,
            Err(e) => {
                return MobilePushResult {
                    error_code: Some("MOBILE_INTAKE_UNAVAILABLE".to_owned()),
                    error_message: Some(format!("Lỗi gửi dữ liệu lên máy tính: {e}")),
                    is_network_error: true,
                    ..MobilePushResult::default()
                };
            }
        };

        let mut res = match self
            .client
            .post(url.clone())
            .bearer_auth(&session.access_token)
            .json(&body_value)
            .send()
            .await
        {
            Ok(r) => r,
            Err(err) => return map_push_transport_error(&err),
        };

        if res.status().as_u16() == 401 {
            let Some(refreshed) = self.refresh_session_inner(Some(&session.access_token)).await
            else {
                return auth_expired_result();
            };
            session = refreshed;
            res = match self
                .client
                .post(url)
                .bearer_auth(&session.access_token)
                .json(&body_value)
                .send()
                .await
            {
                Ok(r) => r,
                Err(err) => return map_push_transport_error(&err),
            };
            if res.status().as_u16() == 401 {
                self.clear_local_session().await;
                return auth_expired_result();
            }
        }

        let status = res.status().as_u16();
        let retry_after = res
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.trim().parse::<u64>().ok());
        let decoded = decode_response_json(res).await;

        if (200..300).contains(&status) {
            return MobilePushResult::from_success_json(&decoded);
        }

        let error_code = extract_error_code(&decoded);
        let server_message = extract_error_message(&decoded);

        if status == 403 {
            let _ = self.sync_context().await;
            return MobilePushResult {
                error_code: Some(error_code.unwrap_or_else(|| "FORBIDDEN".to_owned())),
                error_message: Some(server_message.unwrap_or_else(|| {
                    "Tài khoản không có quyền gửi vào khách sạn này. Đã đồng bộ lại danh sách khách sạn."
                        .to_owned()
                })),
                ..MobilePushResult::default()
            };
        }

        if status == 422 || error_code.as_deref() == Some("MOBILE_INTAKE_VNEID_DYNAMIC_QR") {
            return MobilePushResult {
                error_code: Some(
                    error_code.unwrap_or_else(|| "MOBILE_INTAKE_VNEID_DYNAMIC_QR".to_owned()),
                ),
                error_message: Some(server_message.unwrap_or_else(|| {
                    "Hãy quét mã QR góc phải trên thẻ CCCD gắn chip (không dùng mã QR động VNeID)."
                        .to_owned()
                })),
                ..MobilePushResult::default()
            };
        }

        if status == 413 {
            return MobilePushResult {
                error_code: Some("BODY_LIMIT".to_owned()),
                error_message: Some("Dữ liệu gửi vượt quá giới hạn 64 KB.".to_owned()),
                ..MobilePushResult::default()
            };
        }

        if status == 429 {
            let msg = match retry_after {
                Some(sec) => format!("Gửi quá nhanh. Vui lòng đợi {sec}s rồi bấm Gửi lại."),
                None => "Gửi quá nhanh. Vui lòng đợi vài giây rồi bấm Gửi lại.".to_owned(),
            };
            return MobilePushResult {
                error_code: Some(error_code.unwrap_or_else(|| "RATE_LIMITED".to_owned())),
                error_message: Some(msg),
                retry_after_seconds: retry_after,
                ..MobilePushResult::default()
            };
        }

        if status == 503 {
            return MobilePushResult {
                error_code: Some(
                    error_code.unwrap_or_else(|| "MOBILE_INTAKE_UNAVAILABLE".to_owned()),
                ),
                error_message: Some(server_message.unwrap_or_else(|| {
                    "Máy chủ tạm gián đoạn. Vui lòng bấm Thử gửi lại.".to_owned()
                })),
                is_network_error: true,
                ..MobilePushResult::default()
            };
        }

        MobilePushResult {
            error_code: Some(error_code.unwrap_or_else(|| format!("HTTP_{status}"))),
            error_message: Some(
                server_message
                    .unwrap_or_else(|| format!("Gửi dữ liệu thất bại (HTTP {status}).")),
            ),
            ..MobilePushResult::default()
        }
    }

    fn build_hotel_endpoint_url(&self, hotel_id: &str, suffix: &str) -> CoreResult<Url> {
        let mut url = Url::parse(&self.base_url).map_err(|e| CoreError::InvalidInput {
            reason: format!("invalid base url: {e}"),
        })?;
        {
            let mut segments = url.path_segments_mut().map_err(|()| CoreError::InvalidInput {
                reason: "base url cannot have path segments".to_owned(),
            })?;
            segments.pop_if_empty();
            segments.extend(["api", "mobile-intake", "hotels", hotel_id, suffix]);
        }
        Ok(url)
    }
}

fn auth_expired_result() -> MobilePushResult {
    MobilePushResult {
        error_code: Some("UNAUTHORIZED".to_owned()),
        error_message: Some("Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại.".to_owned()),
        is_auth_expired: true,
        ..MobilePushResult::default()
    }
}

fn map_login_transport_error(err: reqwest::Error) -> CoreError {
    let message = if err.is_timeout() {
        "Kết nối tới máy chủ quá thời gian. Vui lòng kiểm tra mạng và thử lại.".to_owned()
    } else if err.is_connect() {
        "Không có kết nối mạng. Vui lòng kiểm tra Wi-Fi / 4G và thử lại.".to_owned()
    } else {
        format!("Không thể kết nối tới máy chủ: {err}")
    };
    CoreError::Network { message }
}

fn map_push_transport_error(err: &reqwest::Error) -> MobilePushResult {
    let message = if err.is_timeout() {
        "Mất kết nối tới máy chủ (quá thời gian). Bấm Thử gửi lại.".to_owned()
    } else if err.is_connect() {
        "Không có kết nối mạng. Kiểm tra Wi-Fi/4G rồi bấm Thử gửi lại.".to_owned()
    } else {
        format!("Lỗi gửi dữ liệu lên máy tính: {err}")
    };
    MobilePushResult {
        error_code: Some("MOBILE_INTAKE_UNAVAILABLE".to_owned()),
        error_message: Some(message),
        is_network_error: true,
        ..MobilePushResult::default()
    }
}

async fn decode_response_json(res: Response) -> Value {
    let Ok(bytes) = res.bytes().await else {
        return Value::Object(Map::new());
    };
    if bytes.is_empty() {
        return Value::Object(Map::new());
    }
    let text = String::from_utf8_lossy(&bytes);
    if text.trim().is_empty() {
        return Value::Object(Map::new());
    }
    match serde_json::from_str::<Value>(&text) {
        Ok(val) if val.is_object() => val,
        _ => Value::Object(Map::new()),
    }
}

fn extract_error_code(body: &Value) -> Option<String> {
    let raw = body.get("error").or_else(|| body.get("code"))?;
    if let Some(s) = raw.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if let Some(obj) = raw.as_object()
        && let Some(code) = obj.get("code")
    {
        let s = crate::scan::model::json_to_string(Some(code));
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

fn extract_error_message(body: &Value) -> Option<String> {
    if let Some(msg) = body.get("message") {
        if let Some(s) = msg.as_str() {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
        if let Some(arr) = msg.as_array()
            && let Some(first) = arr.first()
        {
            let s = crate::scan::model::json_to_string(Some(first));
            if !s.is_empty() {
                return Some(s);
            }
        }
    }
    if let Some(err) = body.get("error").and_then(Value::as_object)
        && let Some(msg) = err.get("message")
    {
        let s = crate::scan::model::json_to_string(Some(msg));
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

fn insert_trimmed(map: &mut Map<String, Value>, key: &str, value: &str) {
    let trimmed = value.trim();
    if !trimmed.is_empty() {
        map.insert(key.to_owned(), Value::String(trimmed.to_owned()));
    }
}

fn update_if_non_empty(target: &mut String, value: Option<&Value>) {
    let next = crate::scan::model::json_to_string(value);
    if !next.is_empty() {
        *target = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::model::ScanStatus;

    #[test]
    fn builds_guest_payload_and_checks_raw_qr_rules() {
        let rec = ScanRecord {
            id: None,
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdQr,
            document_number: " 079095001234 ".to_owned(),
            old_id_number: String::new(),
            full_name: " Nguyễn Văn An ".to_owned(),
            date_of_birth: "15/05/1995".to_owned(),
            gender: "Nam".to_owned(),
            nationality: "Việt Nam".to_owned(),
            issuing_country: "VNM".to_owned(),
            address: "TP.HCM".to_owned(),
            issue_date: "10/01/2022".to_owned(),
            expiry_date: String::new(),
            note: String::new(),
            raw_data: "079095001234||Nguyễn Văn An|15051995|Nam|TP.HCM|10012022".to_owned(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: Utc::now(),
        };

        let guest = VietSageScanApiClient::build_guest_payload(&rec);
        assert_eq!(guest.get("documentKind").and_then(Value::as_str), Some("cccd"));
        assert_eq!(guest.get("displayName").and_then(Value::as_str), Some("Nguyễn Văn An"));
        assert_eq!(guest.get("identityNumber").and_then(Value::as_str), Some("079095001234"));
        assert!(!guest.contains_key("identityExpiryDate"));
        assert!(VietSageScanApiClient::should_attach_raw_qr(&rec));
    }

    #[test]
    fn omits_bca_untrusted_cccd_number_and_raw_qr_but_keeps_other_fields() {
        let mut rec = ScanRecord {
            id: None,
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdQr,
            document_number: "999095001234".to_owned(),
            old_id_number: String::new(),
            full_name: "Nguyễn Văn An".to_owned(),
            date_of_birth: "15/05/1995".to_owned(),
            gender: "Nam".to_owned(),
            nationality: "Việt Nam".to_owned(),
            issuing_country: "VNM".to_owned(),
            address: "TP.HCM".to_owned(),
            issue_date: String::new(),
            expiry_date: String::new(),
            note: String::new(),
            raw_data: "999095001234|Nguyễn Văn An|15051995|Nam".to_owned(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: Utc::now(),
        };
        let guest = VietSageScanApiClient::build_guest_payload(&rec);
        assert!(!guest.contains_key("identityNumber"));
        assert_eq!(
            guest.get("displayName").and_then(Value::as_str),
            Some("Nguyễn Văn An")
        );
        assert!(!VietSageScanApiClient::should_attach_raw_qr(&rec));

        rec.document_number = "079095001234".to_owned();
        assert!(VietSageScanApiClient::should_attach_raw_qr(&rec));
    }

    #[test]
    fn encodes_hotel_id_safely_in_endpoint_url() -> CoreResult<()> {
        let client = VietSageScanApiClient::new(Some("https://vietsage.com/"), None, None)?;
        let url = client.build_hotel_endpoint_url("hotel/123", "push")?;
        assert_eq!(
            url.as_str(),
            "https://vietsage.com/api/mobile-intake/hotels/hotel%2F123/push"
        );
        Ok(())
    }

    #[test]
    fn rejects_insecure_http_base_url() {
        let err = VietSageScanApiClient::new(Some("http://vietsage.com"), None, None);
        assert!(matches!(err, Err(CoreError::InsecureApiUrl { .. })));
    }
}
