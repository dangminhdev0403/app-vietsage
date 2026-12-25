//! Async HTTP API client and Socket.IO realtime configuration for BuongPhong.
//!
//! Preserves all Flutter `ApiClient`, `AuthApiHandler`, `RoomApiHandler`,
//! `TaskApiHandler`, and `RealtimeClient` endpoints, headers, cookie handling,
//! dual-strategy login (NestJS JWT + NextAuth credentials), 401 refresh retry,
//! and 409 optimistic-concurrency fallback.

use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, AUTHORIZATION, CONTENT_TYPE, COOKIE, HeaderMap, HeaderValue, LOCATION, SET_COOKIE, USER_AGENT};
use reqwest::{Client, Method, redirect};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{Mutex, RwLock};

use crate::config::{DEFAULT_BASE_URL, normalize_base_url};
use crate::error::{CoreError, CoreResult};

use super::housekeeping_rules::map_role_code_to_vietnamese;
use super::models::{AuthResponse, LoginRequest, RoomModel, TaskModel, UserProfileModel, value_to_string};

/// Default VietSage hotel ID fallback used when the user has not selected a hotel.
pub const DEFAULT_HOTEL_ID: &str = "cmsr8ftxx013h01qp1sjkp8s8";
/// Default VietSage hotel display name fallback.
pub const DEFAULT_HOTEL_NAME: &str = "VietSage Hotel";
/// Default housekeeping staff role display name.
pub const DEFAULT_ROLE_HOUSEKEEPING: &str = "Nhân viên buồng phòng";
/// Default service staff role display name.
pub const DEFAULT_ROLE_SERVICE: &str = "Nhân viên phục vụ";
/// User-Agent header sent by the BuongPhong client.
pub const CLIENT_USER_AGENT: &str = "VietSageHousekeeping/1.0 (Android-Rust)";

/// Socket.IO engine path used by VietSage realtime server.
pub const SOCKET_IO_PATH: &str = "/socket.io";
/// Socket.IO namespace for housekeeping/owner realtime updates.
pub const REALTIME_NAMESPACE: &str = "/request-realtime";
/// Error event emitted by the realtime gateway when the ticket or session fails.
pub const REALTIME_ERROR_EVENT: &str = "request_realtime.error";

/// All Socket.IO events subscribed by the BuongPhong realtime client.
pub const REALTIME_EVENTS: &[&str] = &[
    "request_realtime.ready",
    "room_status.updated",
    "housekeeping_task.created",
    "housekeeping_task.claimed",
    "housekeeping_task.started",
    "housekeeping_task.blocked",
    "housekeeping_task.completed",
    "housekeeping_task.reopened",
];

/// Connection parameters required to establish a Socket.IO session to `/request-realtime`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RealtimeConnectionConfig {
    /// Full namespace URL (e.g. `https://vietsage.com/request-realtime`).
    pub socket_url: String,
    /// Socket.IO handshake path (`/socket.io`).
    pub path: String,
    /// Allowed transports (`["websocket", "polling"]`).
    pub transports: Vec<String>,
    /// Auth mode (`"owner"`).
    pub auth_mode: String,
    /// Single-use realtime ticket issued by `POST /hotels/{hotelId}/request-realtime-ticket`.
    pub ticket: String,
    /// List of Socket.IO event names to subscribe to.
    pub events: Vec<String>,
}

impl RealtimeConnectionConfig {
    /// Builds the Socket.IO `auth` handshake payload (`{"mode": "owner", "ticket": "..."}`).
    #[must_use]
    pub fn auth_payload(&self) -> Value {
        json!({
            "mode": self.auth_mode,
            "ticket": self.ticket,
        })
    }
}

/// Mutable session credentials and cookies tracked by [`BuongPhongApiClient`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCredentials {
    /// Bearer access token or `cookie-session-*` marker.
    #[serde(default)]
    pub access_token: String,
    /// JWT refresh token.
    #[serde(default)]
    pub refresh_token: String,
    /// Staff email used for re-authentication fallback.
    #[serde(default)]
    pub email: String,
    /// Staff password used for re-authentication fallback.
    #[serde(default)]
    pub password: String,
    /// Active hotel ID.
    #[serde(default)]
    pub hotel_id: String,
    /// Active hotel display name.
    #[serde(default)]
    pub hotel_name: String,
    /// Raw semicolon-separated cookie header string.
    #[serde(default)]
    pub cookies: String,
    /// Whether the session is currently logged in.
    #[serde(default)]
    pub is_logged_in: bool,
}

#[derive(Debug, Default)]
struct SessionState {
    access_token: String,
    refresh_token: String,
    email: String,
    password: String,
    hotel_id: String,
    hotel_name: String,
    is_logged_in: bool,
    cookies: HashMap<String, String>,
}

impl SessionState {
    fn from_credentials(creds: SessionCredentials) -> Self {
        let mut state = Self {
            access_token: creds.access_token,
            refresh_token: creds.refresh_token,
            email: creds.email,
            password: creds.password,
            hotel_id: creds.hotel_id,
            hotel_name: creds.hotel_name,
            is_logged_in: creds.is_logged_in,
            cookies: HashMap::new(),
        };
        state.load_cookies_str(&creds.cookies);
        state
    }

    fn load_cookies_str(&mut self, raw: &str) {
        if raw.trim().is_empty() {
            return;
        }
        for pair in raw.split(';') {
            let trimmed = pair.trim();
            if let Some((k, v)) = trimmed.split_once('=') {
                let key = k.trim();
                if !key.is_empty() {
                    self.cookies.insert(key.to_owned(), v.trim().to_owned());
                }
            }
        }
    }

    fn cookies_header(&self) -> String {
        self.cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn absorb_set_cookie_headers(&mut self, headers: &HeaderMap) {
        for raw_val in headers.get_all(SET_COOKIE) {
            let Ok(raw_str) = raw_val.to_str() else {
                continue;
            };
            let Some(first_part) = raw_str.split(';').next() else {
                continue;
            };
            let Some((k, v)) = first_part.trim().split_once('=') else {
                continue;
            };
            let key = k.trim();
            if !key.is_empty() {
                self.cookies.insert(key.to_owned(), v.trim().to_owned());
            }
        }
    }

    fn to_credentials(&self) -> SessionCredentials {
        SessionCredentials {
            access_token: self.access_token.clone(),
            refresh_token: self.refresh_token.clone(),
            email: self.email.clone(),
            password: self.password.clone(),
            hotel_id: self.hotel_id.clone(),
            hotel_name: self.hotel_name.clone(),
            cookies: self.cookies_header(),
            is_logged_in: self.is_logged_in,
        }
    }
}

/// Async VietSage BuongPhong HTTP client with cookie jar, bearer/cookie auth,
/// single-flight refresh token rotation, and room/task/realtime helpers.
#[derive(Debug)]
pub struct BuongPhongApiClient {
    base_url: String,
    http: Client,
    no_redirect_http: Client,
    session: RwLock<SessionState>,
    refresh_lock: Mutex<()>,
}

impl BuongPhongApiClient {
    /// Creates a new [`BuongPhongApiClient`] normalized to HTTPS (defaulting to [`DEFAULT_BASE_URL`]).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::InsecureApiUrl`] if `base_url` uses `http://`, or [`CoreError::Network`]
    /// if the underlying TLS/HTTP client cannot be constructed.
    pub fn new(base_url: Option<&str>, credentials: Option<SessionCredentials>) -> CoreResult<Self> {
        let normalized = normalize_base_url(base_url.or(Some(DEFAULT_BASE_URL)))?;
        let http = Client::builder()
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(20))
            .build()?;

        let no_redirect_http = Client::builder()
            .cookie_store(true)
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(25))
            .build()?;

        let state = credentials
            .map(SessionState::from_credentials)
            .unwrap_or_default();

        Ok(Self {
            base_url: normalized,
            http,
            no_redirect_http,
            session: RwLock::new(state),
            refresh_lock: Mutex::new(()),
        })
    }

    /// Returns the normalized HTTPS base URL.
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// Returns a snapshot of the current session credentials and cookies.
    pub async fn credentials(&self) -> SessionCredentials {
        self.session.read().await.to_credentials()
    }

    /// Updates the in-memory session credentials and cookies.
    pub async fn set_credentials(&self, credentials: SessionCredentials) {
        let mut guard = self.session.write().await;
        *guard = SessionState::from_credentials(credentials);
    }

    /// Returns the current semicolon-separated cookie header string.
    pub async fn cookies_string(&self) -> String {
        self.session.read().await.cookies_header()
    }

    /// Resolves an API path against `base_url`, rewriting `/hotels/*` to `/api/hotel-ops/hotels/*`
    /// when targeting `vietsage.com` (matching Flutter's `ApiClient.resolvePath`).
    #[must_use]
    pub fn resolve_path(&self, path: &str) -> String {
        resolve_api_path(&self.base_url, path)
    }

    /// Authenticates via Strategy 1 (`POST /auth/login` + `GET /auth/me`) and falls back
    /// to Strategy 2 (NextAuth `GET /api/auth/csrf` -> `POST /api/auth/callback/credentials`
    /// -> `GET /api/auth/session`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] for invalid credentials or server rejection, or [`CoreError::Network`].
    pub async fn login(&self, request: &LoginRequest) -> CoreResult<AuthResponse> {
        let clean_email = request.email.trim().to_lowercase();
        let clean_password = request.password.trim().to_owned();
        let default_hotel_id = if request.hotel_id.trim().is_empty() {
            DEFAULT_HOTEL_ID.to_owned()
        } else {
            request.hotel_id.trim().to_owned()
        };

        // Strategy 1: Direct NestJS Core Auth (POST /auth/login)
        let direct_url = format!("{}/auth/login", self.base_url);
        let direct_resp = self
            .http
            .post(&direct_url)
            .header(CONTENT_TYPE, "application/json")
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, CLIENT_USER_AGENT)
            .json(&json!({
                "email": clean_email,
                "password": clean_password,
            }))
            .send()
            .await;

        if let Ok(resp) = direct_resp {
            let status = resp.status().as_u16();
            {
                let mut guard = self.session.write().await;
                guard.absorb_set_cookie_headers(resp.headers());
            }
            let body_str = resp.text().await.unwrap_or_default();

            if (200..300).contains(&status) {
                if let Ok(parsed) = serde_json::from_str::<Value>(&body_str) {
                    let data = parsed
                        .get("data")
                        .filter(|v| !v.is_null())
                        .unwrap_or(&parsed);
                    let access_token = value_to_string(data.get("accessToken"));
                    if !access_token.is_empty() {
                        let refresh_token = value_to_string(data.get("refreshToken"));
                        let mut final_hotel_id = default_hotel_id.clone();
                        let mut final_hotel_name = DEFAULT_HOTEL_NAME.to_owned();
                        let mut staff_name = String::new();
                        let mut staff_role = DEFAULT_ROLE_HOUSEKEEPING.to_owned();

                        if let Ok(me_obj) = self
                            .raw_request(Method::GET, "/auth/me", None, Some(&access_token))
                            .await
                        {
                            staff_name = first_non_empty(
                                &me_obj,
                                &["fullName", "name", "username"],
                            )
                            .unwrap_or_default();

                            if let Some(active_role) =
                                me_obj.get("activeRole").and_then(Value::as_object)
                            {
                                let role_name = value_to_string(active_role.get("name"));
                                if !role_name.is_empty() {
                                    staff_role = role_name;
                                } else {
                                    let code = active_role
                                        .get("code")
                                        .or_else(|| active_role.get("baseRoleCode"))
                                        .and_then(Value::as_str);
                                    staff_role = map_role_code_to_vietnamese(code).to_owned();
                                }
                            }

                            if let Some(hotels) =
                                me_obj.get("accessibleHotels").and_then(Value::as_array)
                            {
                                if !hotels.is_empty() {
                                    let mut matched = false;
                                    for h in hotels {
                                        if h.get("id").and_then(Value::as_str)
                                            == Some(default_hotel_id.as_str())
                                        {
                                            let h_name = value_to_string(h.get("name"));
                                            if !h_name.is_empty() {
                                                final_hotel_name = h_name;
                                            }
                                            matched = true;
                                            break;
                                        }
                                    }
                                    if !matched {
                                        if let Some(first) = hotels.first() {
                                            let first_id = value_to_string(first.get("id"));
                                            let first_name = value_to_string(first.get("name"));
                                            if !first_id.is_empty() {
                                                final_hotel_id = first_id;
                                            }
                                            if !first_name.is_empty() {
                                                final_hotel_name = first_name;
                                            }
                                        }
                                    }
                                }
                            }
                        }

                        {
                            let mut guard = self.session.write().await;
                            guard.access_token = access_token.clone();
                            guard.refresh_token = refresh_token.clone();
                            guard.email = clean_email;
                            guard.password = clean_password;
                            guard.hotel_id = final_hotel_id.clone();
                            guard.hotel_name = final_hotel_name.clone();
                            guard.is_logged_in = true;
                        }

                        return Ok(AuthResponse {
                            access_token,
                            refresh_token,
                            hotel_id: final_hotel_id,
                            hotel_name: final_hotel_name,
                            staff_name,
                            staff_role,
                        });
                    }
                }
            } else if status == 400 || status == 401 {
                let err_msg = serde_json::from_str::<Value>(&body_str)
                    .ok()
                    .and_then(|v| {
                        let msg = value_to_string(v.get("message"));
                        if msg.is_empty() { None } else { Some(msg) }
                    })
                    .unwrap_or_else(|| "Sai email hoặc mật khẩu đăng nhập".to_owned());
                return Err(CoreError::Api {
                    status_code: Some(status),
                    error_code: None,
                    message: err_msg,
                });
            }
        }

        // Strategy 2: NextAuth Credentials Flow
        let csrf_resp = self
            .raw_request(Method::GET, "/api/auth/csrf", None, None)
            .await
            .unwrap_or_else(|_| Value::Object(Map::new()));
        let csrf_token = value_to_string(csrf_resp.get("csrfToken"));
        if csrf_token.is_empty() {
            return Err(CoreError::Api {
                status_code: Some(400),
                error_code: None,
                message: "Không lấy được mã xác thực CSRF từ máy chủ".to_owned(),
            });
        }

        let callback_url = format!("{}/hotels/housekeeping", self.base_url);
        let form_body = [
            format!("email={}", encode_uri_component(&clean_email)),
            format!("password={}", encode_uri_component(&clean_password)),
            format!("csrfToken={}", encode_uri_component(&csrf_token)),
            format!("callbackUrl={}", encode_uri_component(&callback_url)),
            "json=true".to_owned(),
        ]
        .join("&");

        let cookie_header = self.session.read().await.cookies_header();
        let mut req_builder = self
            .no_redirect_http
            .post(format!("{}/api/auth/callback/credentials", self.base_url))
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(ACCEPT, "application/json")
            .header(USER_AGENT, CLIENT_USER_AGENT)
            .body(form_body);

        if !cookie_header.is_empty() {
            req_builder = req_builder.header(COOKIE, cookie_header);
        }

        let resp = req_builder.send().await?;
        let status = resp.status().as_u16();
        let location = resp
            .headers()
            .get(LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_owned();
        {
            let mut guard = self.session.write().await;
            guard.absorb_set_cookie_headers(resp.headers());
        }
        let body_str = resp.text().await.unwrap_or_default();

        if body_str.contains("error=")
            || body_str.contains("CredentialsSignin")
            || location.contains("error=")
            || location.contains("CredentialsSignin")
        {
            return Err(CoreError::Api {
                status_code: Some(401),
                error_code: None,
                message: "Sai email hoặc mật khẩu đăng nhập".to_owned(),
            });
        }

        if status != 200 && status != 302 {
            return Err(CoreError::Api {
                status_code: Some(status),
                error_code: None,
                message: format!("Đăng nhập thất bại (Mã {status})"),
            });
        }

        let session_resp = self
            .raw_request(Method::GET, "/api/auth/session", None, None)
            .await
            .map_err(|_| CoreError::Api {
                status_code: Some(401),
                error_code: None,
                message: "Không thể xác thực phiên đăng nhập".to_owned(),
            })?;

        let user = session_resp
            .get("user")
            .filter(|v| v.is_object())
            .unwrap_or(&session_resp);

        let is_empty_user = user.as_object().is_none_or(Map::is_empty);
        if is_empty_user {
            return Err(CoreError::Api {
                status_code: Some(401),
                error_code: None,
                message: "Sai email hoặc mật khẩu đăng nhập".to_owned(),
            });
        }

        let staff_name = first_non_empty(user, &["name", "fullName"]).unwrap_or_default();
        let role_code = session_resp
            .get("activeRoleCode")
            .and_then(Value::as_str)
            .or_else(|| user.get("role").and_then(Value::as_str));
        let staff_role = map_role_code_to_vietnamese(role_code).to_owned();
        let final_hotel_id = first_non_empty(user, &["hotelId"]).unwrap_or(default_hotel_id);
        let final_hotel_name =
            first_non_empty(user, &["hotelName"]).unwrap_or_else(|| DEFAULT_HOTEL_NAME.to_owned());

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let cookie_token = format!("cookie-session-{now_ms}");

        {
            let mut guard = self.session.write().await;
            guard.access_token = cookie_token.clone();
            guard.refresh_token.clear();
            guard.email = clean_email;
            guard.password = clean_password;
            guard.hotel_id = final_hotel_id.clone();
            guard.hotel_name = final_hotel_name.clone();
            guard.is_logged_in = true;
        }

        Ok(AuthResponse {
            access_token: cookie_token,
            refresh_token: String::new(),
            hotel_id: final_hotel_id,
            hotel_name: final_hotel_name,
            staff_name,
            staff_role,
        })
    }

    /// Refreshes the active session token using single-flight locking:
    /// 1. `POST /auth/refresh`
    /// 2. `POST /api/auth/token/refresh`
    /// 3. Re-login using stored email & password
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] (401) if all refresh strategies fail.
    pub async fn refresh_token(&self) -> CoreResult<String> {
        let _refresh_guard = self.refresh_lock.lock().await;

        let (r_token, email, password, hotel_id) = {
            let guard = self.session.read().await;
            (
                guard.refresh_token.clone(),
                guard.email.clone(),
                guard.password.clone(),
                guard.hotel_id.clone(),
            )
        };

        if !r_token.is_empty() {
            for endpoint in ["/auth/refresh", "/api/auth/token/refresh"] {
                let payload = json!({ "refreshToken": r_token });
                if let Ok(res) = self
                    .raw_request(Method::POST, endpoint, Some(&payload), None)
                    .await
                {
                    let new_token = first_non_empty(&res, &["accessToken", "token"])
                        .unwrap_or_default();
                    if !new_token.is_empty() {
                        let new_refresh = first_non_empty(&res, &["refreshToken"])
                            .unwrap_or_else(|| r_token.clone());
                        let mut guard = self.session.write().await;
                        guard.access_token = new_token.clone();
                        guard.refresh_token = new_refresh;
                        return Ok(new_token);
                    }
                }
            }
        }

        if !email.is_empty() && !password.is_empty() {
            let login_req = LoginRequest::new(email, password, hotel_id);
            if let Ok(auth) = self.login(&login_req).await {
                if !auth.access_token.is_empty() {
                    return Ok(auth.access_token);
                }
            }
        }

        Err(CoreError::Api {
            status_code: Some(401),
            error_code: None,
            message: "Phiên làm việc đã hết hạn.".to_owned(),
        })
    }

    /// Fetches the authenticated staff profile via `GET /auth/me` (when using bearer token)
    /// or `GET /api/auth/session` (NextAuth fallback).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] if both endpoints fail.
    pub async fn fetch_user_profile(&self) -> CoreResult<UserProfileModel> {
        let (token, saved_hotel_id, saved_hotel_name) = {
            let guard = self.session.read().await;
            (
                guard.access_token.clone(),
                if guard.hotel_id.is_empty() {
                    DEFAULT_HOTEL_ID.to_owned()
                } else {
                    guard.hotel_id.clone()
                },
                if guard.hotel_name.is_empty() {
                    DEFAULT_HOTEL_NAME.to_owned()
                } else {
                    guard.hotel_name.clone()
                },
            )
        };

        if !token.is_empty() && !token.starts_with("cookie-") {
            if let Ok(me_data) = self.raw_request(Method::GET, "/auth/me", None, None).await {
                let mut profile = UserProfileModel::from_json_value(&me_data);
                if let Some(active_role) = me_data.get("activeRole").and_then(Value::as_object) {
                    let role_name = value_to_string(active_role.get("name"));
                    if role_name.is_empty() {
                        let code = active_role.get("code").and_then(Value::as_str);
                        profile.role = map_role_code_to_vietnamese(code).to_owned();
                    }
                }
                profile.hotel_id = saved_hotel_id.clone();
                profile.hotel_name = saved_hotel_name.clone();

                if let Some(hotels) = me_data.get("accessibleHotels").and_then(Value::as_array) {
                    for h in hotels {
                        if h.get("id").and_then(Value::as_str) == Some(saved_hotel_id.as_str()) {
                            let h_name = value_to_string(h.get("name"));
                            if !h_name.is_empty() {
                                profile.hotel_name = h_name;
                            }
                            break;
                        }
                    }
                }
                return Ok(profile);
            }
        }

        let session_resp = self
            .raw_request(Method::GET, "/api/auth/session", None, None)
            .await?;
        let user = session_resp
            .get("user")
            .filter(|v| v.is_object())
            .unwrap_or(&session_resp);

        let name = first_non_empty(user, &["name", "fullName"]).unwrap_or_default();
        let role_code = session_resp
            .get("activeRoleCode")
            .and_then(Value::as_str)
            .or_else(|| user.get("role").and_then(Value::as_str));
        let role = map_role_code_to_vietnamese(role_code).to_owned();
        let hotel_id = first_non_empty(user, &["hotelId"]).unwrap_or(saved_hotel_id);
        let hotel_name = first_non_empty(user, &["hotelName"]).unwrap_or(saved_hotel_name);

        Ok(UserProfileModel {
            id: first_non_empty(user, &["id", "_id"]).unwrap_or_default(),
            name,
            email: value_to_string(user.get("email")),
            role,
            role_code: role_code.unwrap_or_default().to_owned(),
            hotel_id,
            hotel_name,
        })
    }

    /// Calls `POST /api/auth/signout` and always clears local tokens and cookies.
    pub async fn logout(&self) -> CoreResult<bool> {
        let _ = self
            .raw_request(Method::POST, "/api/auth/signout", None, None)
            .await;
        let mut guard = self.session.write().await;
        guard.cookies.clear();
        guard.access_token.clear();
        guard.refresh_token.clear();
        guard.is_logged_in = false;
        Ok(true)
    }

    /// Fetches rooms for `hotel_id` (`GET /hotels/{hotelId}/rooms?limit=100[&status={status}]`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn get_rooms(
        &self,
        hotel_id: &str,
        status: Option<&str>,
    ) -> CoreResult<Vec<RoomModel>> {
        let mut path = format!("/hotels/{}/rooms?limit=100", encode_uri_component(hotel_id));
        if let Some(st) = status.filter(|s| !s.is_empty()) {
            path.push_str("&status=");
            path.push_str(&encode_uri_component(st));
        }

        let data = self.request_with_retry(Method::GET, &path, None).await?;
        let items = data
            .get("items")
            .or_else(|| data.get("data"))
            .and_then(Value::as_array);

        let rooms = items
            .map(|arr| {
                arr.iter()
                    .filter(|v| v.is_object())
                    .map(RoomModel::from_json_value)
                    .collect()
            })
            .unwrap_or_default();

        Ok(rooms)
    }

    /// Fetches a single room by ID (`GET /hotels/{hotelId}/rooms/{roomId}`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn get_room_by_id(&self, hotel_id: &str, room_id: &str) -> CoreResult<RoomModel> {
        let path = format!(
            "/hotels/{}/rooms/{}",
            encode_uri_component(hotel_id),
            encode_uri_component(room_id)
        );
        let data = self.request_with_retry(Method::GET, &path, None).await?;
        let room_json = data.get("data").filter(|v| v.is_object()).unwrap_or(&data);
        Ok(RoomModel::from_json_value(room_json))
    }

    /// Looks up a room by QR token (`GET /hotels/housekeeping/rooms/by-qr/{qrCode}`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn get_room_by_qr(&self, qr_code: &str) -> CoreResult<RoomModel> {
        let path = format!(
            "/hotels/housekeeping/rooms/by-qr/{}",
            encode_uri_component(qr_code)
        );
        let data = self.request_with_retry(Method::GET, &path, None).await?;
        let room_json = data
            .get("room")
            .filter(|v| v.is_object())
            .or_else(|| data.get("data").filter(|v| v.is_object()))
            .unwrap_or(&data);
        Ok(RoomModel::from_json_value(room_json))
    }

    /// Marks a room as ready (`PATCH /hotels/{hotelId}/rooms/{roomId}/ready`).
    ///
    /// If the server responds with `409 Conflict` (stale `expectedUpdatedAt`), automatically
    /// retries once with an empty JSON object `{}` matching Flutter's `RoomApiHandler.markRoomReady`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn mark_room_ready(
        &self,
        hotel_id: &str,
        room_id: &str,
        expected_updated_at: Option<&str>,
    ) -> CoreResult<bool> {
        let path = format!(
            "/hotels/{}/rooms/{}/ready",
            encode_uri_component(hotel_id),
            encode_uri_component(room_id)
        );

        let mut body = Map::new();
        if let Some(ts) = expected_updated_at.filter(|s| !s.is_empty()) {
            body.insert("expectedUpdatedAt".to_owned(), Value::String(ts.to_owned()));
        }
        let body_val = Value::Object(body);

        match self
            .request_with_retry(Method::PATCH, &path, Some(&body_val))
            .await
        {
            Ok(_) => Ok(true),
            Err(CoreError::Api {
                status_code: Some(409),
                ..
            }) => {
                let empty = json!({});
                self.request_with_retry(Method::PATCH, &path, Some(&empty))
                    .await?;
                Ok(true)
            }
            Err(err) => Err(err),
        }
    }

    /// Requests a room re-clean (`POST /hotels/{hotelId}/rooms/{roomId}/re-clean`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn re_clean_room(&self, hotel_id: &str, room_id: &str) -> CoreResult<bool> {
        let path = format!(
            "/hotels/{}/rooms/{}/re-clean",
            encode_uri_component(hotel_id),
            encode_uri_component(room_id)
        );
        let empty = json!({});
        self.request_with_retry(Method::POST, &path, Some(&empty))
            .await?;
        Ok(true)
    }

    /// Fetches housekeeping tasks for a room (`GET /hotels/{hotelId}/housekeeping/tasks?roomId={roomId}&limit=10`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn get_tasks_by_room(
        &self,
        hotel_id: &str,
        room_id: &str,
    ) -> CoreResult<Vec<TaskModel>> {
        let path = format!(
            "/hotels/{}/housekeeping/tasks?roomId={}&limit=10",
            encode_uri_component(hotel_id),
            encode_uri_component(room_id)
        );
        let data = self.request_with_retry(Method::GET, &path, None).await?;
        let items = data
            .get("items")
            .or_else(|| data.get("data"))
            .and_then(Value::as_array);

        let tasks = items
            .map(|arr| {
                arr.iter()
                    .filter(|v| v.is_object())
                    .map(TaskModel::from_json_value)
                    .collect()
            })
            .unwrap_or_default();

        Ok(tasks)
    }

    /// Executes a housekeeping task action (`POST /hotels/{hotelId}/housekeeping/tasks/{taskId}/{endpoint}`).
    ///
    /// Common `endpoint` values: `"claim"`, `"start"`, `"block"`, `"complete"`, `"reopen"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn mutate_task(
        &self,
        hotel_id: &str,
        task_id: &str,
        endpoint: &str,
        expected_version: Option<i64>,
    ) -> CoreResult<Value> {
        let path = format!(
            "/hotels/{}/housekeeping/tasks/{}/{}",
            encode_uri_component(hotel_id),
            encode_uri_component(task_id),
            endpoint
        );
        let mut body = Map::new();
        if let Some(version) = expected_version {
            body.insert("expectedVersion".to_owned(), json!(version));
        }
        self.request_with_retry(Method::POST, &path, Some(&Value::Object(body)))
            .await
    }

    /// Updates a housekeeping task status (`PATCH /hotels/{hotelId}/housekeeping/tasks/{taskId}`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] or [`CoreError::Network`] on failure.
    pub async fn update_task_status(
        &self,
        hotel_id: &str,
        task_id: &str,
        status: &str,
    ) -> CoreResult<bool> {
        let path = format!(
            "/hotels/{}/housekeeping/tasks/{}",
            encode_uri_component(hotel_id),
            encode_uri_component(task_id)
        );
        let payload = json!({ "status": status });
        self.request_with_retry(Method::PATCH, &path, Some(&payload))
            .await?;
        Ok(true)
    }

    /// Requests a single-use Socket.IO realtime ticket (`POST /hotels/{hotelId}/request-realtime-ticket`).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Api`] if the server returns an empty ticket or error, or [`CoreError::Network`].
    pub async fn request_realtime_ticket(&self, hotel_id: &str) -> CoreResult<String> {
        let path = format!(
            "/hotels/{}/request-realtime-ticket",
            encode_uri_component(hotel_id)
        );
        let data = self.request_with_retry(Method::POST, &path, None).await?;
        let ticket = value_to_string(data.get("ticket"));
        if ticket.is_empty() {
            return Err(CoreError::Api {
                status_code: Some(500),
                error_code: None,
                message: "Empty realtime ticket received.".to_owned(),
            });
        }
        Ok(ticket)
    }

    /// Fetches a realtime ticket and builds a [`RealtimeConnectionConfig`] matching Flutter's `RealtimeClient`.
    ///
    /// # Errors
    ///
    /// Propagates errors from [`Self::request_realtime_ticket`].
    pub async fn build_realtime_config(
        &self,
        hotel_id: &str,
    ) -> CoreResult<RealtimeConnectionConfig> {
        let ticket = self.request_realtime_ticket(hotel_id).await?;
        Ok(RealtimeConnectionConfig {
            socket_url: format!("{}{}", self.base_url, REALTIME_NAMESPACE),
            path: SOCKET_IO_PATH.to_owned(),
            transports: vec!["websocket".to_owned(), "polling".to_owned()],
            auth_mode: "owner".to_owned(),
            ticket,
            events: REALTIME_EVENTS.iter().map(|s| (*s).to_owned()).collect(),
        })
    }

    /// Executes an authenticated JSON request with automatic 401 token refresh + single retry.
    async fn request_with_retry(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> CoreResult<Value> {
        match self.raw_request(method.clone(), path, body, None).await {
            Ok(data) => Ok(data),
            Err(CoreError::Api {
                status_code: Some(401),
                ..
            }) => {
                let is_logged_in = self.session.read().await.is_logged_in;
                if !is_logged_in {
                    return Err(CoreError::Api {
                        status_code: Some(401),
                        error_code: None,
                        message: "Phiên làm việc đã hết hạn.".to_owned(),
                    });
                }

                match self.refresh_token().await {
                    Ok(new_token) => {
                        self.raw_request(method, path, body, Some(&new_token)).await
                    }
                    Err(_) => Err(CoreError::Api {
                        status_code: Some(401),
                        error_code: None,
                        message: "Phiên làm việc đang được đồng bộ lại. Vui lòng thử lại sau giây lát."
                            .to_owned(),
                    }),
                }
            }
            Err(err) => Err(err),
        }
    }

    async fn raw_request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
        override_token: Option<&str>,
    ) -> CoreResult<Value> {
        let full_url = format!("{}{}", self.base_url, self.resolve_path(path));
        let headers = self.build_headers(override_token, body.is_some()).await;

        let mut builder = self.http.request(method, &full_url).headers(headers);
        if let Some(payload) = body {
            builder = builder.json(payload);
        }

        let resp = builder.send().await?;
        let status_code = resp.status().as_u16();
        {
            let mut guard = self.session.write().await;
            guard.absorb_set_cookie_headers(resp.headers());
        }

        let response_body = resp.text().await?;
        let trimmed = response_body.trim();

        let parsed: Value = if trimmed.starts_with('{') || trimmed.starts_with('[') {
            serde_json::from_str(trimmed).unwrap_or_else(|_| Value::Object(Map::new()))
        } else if (200..300).contains(&status_code) {
            Value::Object(Map::new())
        } else {
            return Err(CoreError::Api {
                status_code: Some(status_code),
                error_code: None,
                message: format!("Máy chủ phản hồi ({status_code})"),
            });
        };

        if !(200..300).contains(&status_code) {
            let mut msg = format!("Yêu cầu thất bại ({status_code})");
            if let Some(obj) = parsed.as_object() {
                if let Some(detail) = obj
                    .get("data")
                    .and_then(Value::as_object)
                    .and_then(|d| d.get("detail"))
                    .and_then(|v| {
                        let s = value_to_string(Some(v));
                        if s.is_empty() { None } else { Some(s) }
                    })
                {
                    msg = detail;
                } else if let Some(m) = first_non_empty(&parsed, &["message", "error"]) {
                    msg = m;
                }
            }
            return Err(CoreError::Api {
                status_code: Some(status_code),
                error_code: None,
                message: msg,
            });
        }

        match parsed {
            Value::Object(mut map) => {
                if let Some(data_val) = map.remove("data") {
                    match data_val {
                        Value::Object(inner) => return Ok(Value::Object(inner)),
                        Value::Array(items) => return Ok(json!({ "items": items })),
                        other => {
                            map.insert("data".to_owned(), other);
                        }
                    }
                }
                Ok(Value::Object(map))
            }
            Value::Array(items) => Ok(json!({ "items": items })),
            _ => Ok(Value::Object(Map::new())),
        }
    }

    async fn build_headers(&self, override_token: Option<&str>, has_body: bool) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("vi"));
        headers.insert(USER_AGENT, HeaderValue::from_static(CLIENT_USER_AGENT));
        if has_body {
            headers.insert(
                CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            );
        }

        let guard = self.session.read().await;
        let token = override_token.unwrap_or(guard.access_token.as_str());
        if !token.is_empty() && !token.starts_with("cookie-") {
            if let Ok(val) = HeaderValue::from_str(&format!("Bearer {token}")) {
                headers.insert(AUTHORIZATION, val);
            }
        }
        let cookie_str = guard.cookies_header();
        if !cookie_str.is_empty() {
            if let Ok(val) = HeaderValue::from_str(&cookie_str) {
                headers.insert(COOKIE, val);
            }
        }
        headers
    }
}

/// Resolves an API path against `base_url`, rewriting `/hotels/*` to `/api/hotel-ops/hotels/*`
/// when targeting `vietsage.com`.
#[must_use]
pub fn resolve_api_path(base_url: &str, path: &str) -> String {
    if base_url.contains("vietsage.com") && path.starts_with("/hotels/") {
        format!("/api/hotel-ops{path}")
    } else {
        path.to_owned()
    }
}

/// Percent-encodes a URI path or query component (matching JS/Dart `encodeURIComponent`).
#[must_use]
pub fn encode_uri_component(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        let is_unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if is_unreserved {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 0x0F)]));
        }
    }
    out
}

fn first_non_empty(value: &Value, keys: &[&str]) -> Option<String> {
    let map = value.as_object()?;
    for key in keys {
        let s = value_to_string(map.get(*key));
        if !s.is_empty() {
            return Some(s);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_api_path_rewrites_hotels_only_on_vietsage_domain() {
        assert_eq!(
            resolve_api_path("https://vietsage.com", "/hotels/h1/rooms?limit=100"),
            "/api/hotel-ops/hotels/h1/rooms?limit=100"
        );
        assert_eq!(
            resolve_api_path("https://vietsage.com", "/auth/login"),
            "/auth/login"
        );
        assert_eq!(
            resolve_api_path("https://api.example.com", "/hotels/h1/rooms"),
            "/hotels/h1/rooms"
        );
    }

    #[test]
    fn encode_uri_component_encodes_reserved_and_utf8_bytes() {
        assert_eq!(encode_uri_component("room 305/A"), "room%20305%2FA");
        assert_eq!(encode_uri_component("h1_test-2.0~"), "h1_test-2.0~");
    }

    #[test]
    fn realtime_config_auth_payload_matches_flutter() {
        let cfg = RealtimeConnectionConfig {
            socket_url: "https://vietsage.com/request-realtime".to_owned(),
            path: SOCKET_IO_PATH.to_owned(),
            transports: vec!["websocket".to_owned(), "polling".to_owned()],
            auth_mode: "owner".to_owned(),
            ticket: "tkt-123".to_owned(),
            events: REALTIME_EVENTS.iter().map(|s| (*s).to_owned()).collect(),
        };
        assert_eq!(
            cfg.auth_payload(),
            json!({ "mode": "owner", "ticket": "tkt-123" })
        );
        assert_eq!(cfg.events.len(), 8);
    }
}
