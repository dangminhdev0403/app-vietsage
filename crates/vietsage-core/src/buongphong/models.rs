//! Data models for the BuongPhong (housekeeping) domain.
//!
//! All models mirror the Flutter reference DTOs and support tolerant JSON
//! parsing for the multiple backend payload shapes returned by VietSage APIs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Generic API response envelope returned by VietSage endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiResponse<T> {
    /// Whether the API call succeeded.
    pub success: bool,
    /// Human-readable server message, if any.
    #[serde(default)]
    pub message: String,
    /// Optional parsed payload data.
    #[serde(default)]
    pub data: Option<T>,
    /// HTTP status code associated with the response.
    #[serde(default = "default_status_code")]
    pub status_code: u16,
}

const fn default_status_code() -> u16 {
    200
}

impl<T> ApiResponse<T> {
    /// Parses a JSON value into an [`ApiResponse`] using a custom payload parser.
    pub fn from_json_value<F>(value: &Value, parse_data: F) -> Self
    where
        F: FnOnce(&Value) -> Option<T>,
    {
        let status_code = value
            .get("statusCode")
            .and_then(parse_u16_value)
            .unwrap_or(200);

        let success = value
            .get("success")
            .and_then(Value::as_bool)
            .unwrap_or((200..300).contains(&status_code));

        let raw_data = value.get("data").filter(|v| !v.is_null()).unwrap_or(value);
        let data = if raw_data.is_null() {
            None
        } else {
            parse_data(raw_data)
        };

        let message = value_to_string(value.get("message"));

        Self {
            success,
            message,
            data,
            status_code,
        }
    }
}

/// Authentication response returned after a successful login.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthResponse {
    /// Bearer access token or synthetic `cookie-session-*` marker.
    #[serde(default)]
    pub access_token: String,
    /// Refresh token for JWT token rotation.
    #[serde(default)]
    pub refresh_token: String,
    /// Active hotel identifier.
    #[serde(default)]
    pub hotel_id: String,
    /// Active hotel display name.
    #[serde(default)]
    pub hotel_name: String,
    /// Authenticated staff member's display name.
    #[serde(default)]
    pub staff_name: String,
    /// Authenticated staff member's role label.
    #[serde(default)]
    pub staff_role: String,
}

impl AuthResponse {
    /// Parses an [`AuthResponse`] from a raw JSON object, supporting snake_case and camelCase aliases.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        Self {
            access_token: first_non_empty_string(value, &["accessToken", "access_token", "token"])
                .unwrap_or_default(),
            refresh_token: first_non_empty_string(value, &["refreshToken", "refresh_token"])
                .unwrap_or_default(),
            hotel_id: value_to_string(value.get("hotelId")),
            hotel_name: value_to_string(value.get("hotelName")),
            staff_name: first_non_empty_string(value, &["staffName", "name"]).unwrap_or_default(),
            staff_role: first_non_empty_string(value, &["staffRole", "role"]).unwrap_or_default(),
        }
    }
}

/// Credentials payload used to authenticate a housekeeping staff member.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    /// Staff email address.
    pub email: String,
    /// Staff password.
    pub password: String,
    /// Optional preferred hotel ID.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hotel_id: String,
}

impl LoginRequest {
    /// Creates a new [`LoginRequest`].
    #[must_use]
    pub fn new(
        email: impl Into<String>,
        password: impl Into<String>,
        hotel_id: impl Into<String>,
    ) -> Self {
        Self {
            email: email.into(),
            password: password.into(),
            hotel_id: hotel_id.into(),
        }
    }

    /// Converts the login request into the normalized JSON payload expected by the API.
    #[must_use]
    pub fn to_payload_json(&self) -> Value {
        let mut map = Map::new();
        map.insert(
            "email".to_owned(),
            Value::String(self.email.trim().to_lowercase()),
        );
        map.insert(
            "password".to_owned(),
            Value::String(self.password.trim().to_owned()),
        );
        let trimmed_hotel = self.hotel_id.trim();
        if !trimmed_hotel.is_empty() {
            map.insert(
                "hotelId".to_owned(),
                Value::String(trimmed_hotel.to_owned()),
            );
        }
        Value::Object(map)
    }
}

/// Request payload used to refresh an expired JWT access token.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshTokenRequest {
    /// Refresh token string.
    pub refresh_token: String,
}

impl RefreshTokenRequest {
    /// Creates a new [`RefreshTokenRequest`] with trimmed token content.
    #[must_use]
    pub fn new(refresh_token: impl Into<String>) -> Self {
        Self {
            refresh_token: refresh_token.into().trim().to_owned(),
        }
    }

    /// Converts the refresh request into its JSON payload.
    #[must_use]
    pub fn to_payload_json(&self) -> Value {
        json!({
            "refreshToken": self.refresh_token.trim(),
        })
    }
}

/// Room entity with optional merged housekeeping task metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomModel {
    /// Unique room identifier.
    pub id: String,
    /// Display room number (e.g. `"305"`).
    pub room_number: String,
    /// Floor label.
    #[serde(default)]
    pub floor: String,
    /// Uppercase room status (e.g. `"AVAILABLE"`, `"DIRTY"`, `"PROCESSING"`).
    #[serde(default = "default_room_status")]
    pub status: String,
    /// Room type name (e.g. `"Standard"`, `"Tiêu chuẩn"`).
    #[serde(default = "default_room_type")]
    pub room_type: String,
    /// Parent hotel ID.
    #[serde(default)]
    pub hotel_id: String,
    /// Cleaning status (e.g. `"CLEAN"`, `"DIRTY"`).
    #[serde(default = "default_clean_status")]
    pub clean_status: String,
    /// ISO-8601 timestamp of last update (used for optimistic concurrency).
    #[serde(default)]
    pub updated_at: String,
    /// Optimistic concurrency version number.
    #[serde(default = "default_version")]
    pub version: i64,
    /// Associated housekeeping task ID, if merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// Associated housekeeping task status, if merged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_status: Option<String>,
    /// Task priority (e.g. `"NORMAL"`, `"HIGH"`, `"URGENT"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority: Option<String>,
    /// Assigned staff user ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_to: Option<String>,
    /// Assigned staff display name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assigned_to_name: Option<String>,
    /// Task or room note/description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

fn default_room_status() -> String {
    "AVAILABLE".to_owned()
}

fn default_room_type() -> String {
    "Standard".to_owned()
}

fn default_clean_status() -> String {
    "CLEAN".to_owned()
}

const fn default_version() -> i64 {
    1
}

impl Default for RoomModel {
    fn default() -> Self {
        Self {
            id: String::new(),
            room_number: String::new(),
            floor: String::new(),
            status: default_room_status(),
            room_type: default_room_type(),
            hotel_id: String::new(),
            clean_status: default_clean_status(),
            updated_at: String::new(),
            version: default_version(),
            task_id: None,
            task_status: None,
            priority: None,
            assigned_to: None,
            assigned_to_name: None,
            description: None,
        }
    }
}

impl RoomModel {
    /// Parses a [`RoomModel`] from a raw JSON object using exact Flutter fallback keys.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let id = first_present_string(value, &["id", "_id", "roomId"]).unwrap_or_default();
        let room_number = first_present_string(value, &["roomNumber", "number", "name"])
            .unwrap_or_else(|| "--".to_owned());
        let floor = first_present_string(value, &["floor", "roomFloor"]).unwrap_or_default();
        let status = first_present_string(value, &["status"])
            .unwrap_or_else(|| "AVAILABLE".to_owned())
            .to_uppercase();
        let room_type = first_present_string(value, &["roomType", "type", "roomTypeName"])
            .unwrap_or_else(|| "Tiêu chuẩn".to_owned());
        let hotel_id = value_to_string(value.get("hotelId"));
        let clean_status = first_present_string(value, &["cleanStatus", "cleaningStatus"])
            .unwrap_or_else(|| "CLEAN".to_owned());
        let updated_at = value_to_string(value.get("updatedAt"));
        let version = value.get("version").and_then(parse_i64_value).unwrap_or(1);

        let task_id = optional_present_string(value.get("taskId")).or_else(|| {
            if value.as_object().is_some_and(|m| m.contains_key("roomId")) {
                optional_present_string(value.get("id"))
            } else {
                None
            }
        });

        let task_status = optional_present_string(value.get("taskStatus"));
        let priority = Some(
            first_present_string(value, &["priority"])
                .unwrap_or_else(|| "NORMAL".to_owned())
                .to_uppercase(),
        );
        let assigned_to = optional_present_string(value.get("assignedTo"));
        let assigned_to_name = Some(
            first_present_string(value, &["assignedToName", "assignedName"]).unwrap_or_default(),
        );
        let description =
            Some(first_present_string(value, &["description", "note"]).unwrap_or_default());

        Self {
            id,
            room_number,
            floor,
            status,
            room_type,
            hotel_id,
            clean_status,
            updated_at,
            version,
            task_id,
            task_status,
            priority,
            assigned_to,
            assigned_to_name,
            description,
        }
    }

    /// Serializes this [`RoomModel`] to a JSON value matching Flutter's `RoomModel.toJson()`.
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("id".to_owned(), Value::String(self.id.clone()));
        map.insert("roomId".to_owned(), Value::String(self.id.clone()));
        map.insert(
            "roomNumber".to_owned(),
            Value::String(self.room_number.clone()),
        );
        map.insert("floor".to_owned(), Value::String(self.floor.clone()));
        map.insert("status".to_owned(), Value::String(self.status.clone()));
        map.insert("roomType".to_owned(), Value::String(self.room_type.clone()));
        map.insert("hotelId".to_owned(), Value::String(self.hotel_id.clone()));
        map.insert(
            "cleanStatus".to_owned(),
            Value::String(self.clean_status.clone()),
        );
        map.insert(
            "updatedAt".to_owned(),
            Value::String(self.updated_at.clone()),
        );
        map.insert("version".to_owned(), json!(self.version));
        if let Some(ref v) = self.task_id {
            map.insert("taskId".to_owned(), Value::String(v.clone()));
        }
        if let Some(ref v) = self.task_status {
            map.insert("taskStatus".to_owned(), Value::String(v.clone()));
        }
        if let Some(ref v) = self.priority {
            map.insert("priority".to_owned(), Value::String(v.clone()));
        }
        if let Some(ref v) = self.assigned_to {
            map.insert("assignedTo".to_owned(), Value::String(v.clone()));
        }
        if let Some(ref v) = self.assigned_to_name {
            map.insert("assignedToName".to_owned(), Value::String(v.clone()));
        }
        if let Some(ref v) = self.description {
            map.insert("description".to_owned(), Value::String(v.clone()));
        }
        Value::Object(map)
    }
}

/// Housekeeping task entity associated with a room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskModel {
    /// Unique task identifier.
    pub id: String,
    /// Target room identifier.
    pub room_id: String,
    /// Target room number.
    #[serde(default)]
    pub room_number: String,
    /// Task title.
    #[serde(default)]
    pub title: String,
    /// Task description or note.
    #[serde(default)]
    pub description: String,
    /// Uppercase task status (e.g. `"PENDING"`, `"QUEUED"`, `"IN_PROGRESS"`, `"COMPLETED"`).
    #[serde(default = "default_task_status")]
    pub status: String,
    /// Uppercase task priority (e.g. `"NORMAL"`, `"HIGH"`, `"URGENT"`).
    #[serde(default = "default_task_priority")]
    pub priority: String,
    /// Assigned staff ID.
    #[serde(default)]
    pub assigned_to: String,
    /// Assigned staff display name.
    #[serde(default)]
    pub assigned_to_name: String,
    /// ISO-8601 creation timestamp.
    #[serde(default)]
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    #[serde(default)]
    pub updated_at: String,
    /// Optimistic concurrency version number.
    #[serde(default = "default_version")]
    pub version: i64,
}

fn default_task_status() -> String {
    "PENDING".to_owned()
}

fn default_task_priority() -> String {
    "NORMAL".to_owned()
}

impl Default for TaskModel {
    fn default() -> Self {
        Self {
            id: String::new(),
            room_id: String::new(),
            room_number: String::new(),
            title: String::new(),
            description: String::new(),
            status: default_task_status(),
            priority: default_task_priority(),
            assigned_to: String::new(),
            assigned_to_name: String::new(),
            created_at: String::new(),
            updated_at: String::new(),
            version: default_version(),
        }
    }
}

impl TaskModel {
    /// Parses a [`TaskModel`] from a raw JSON object using exact Flutter fallback keys.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        Self {
            id: first_present_string(value, &["id", "_id"]).unwrap_or_default(),
            room_id: value_to_string(value.get("roomId")),
            room_number: value_to_string(value.get("roomNumber")),
            title: value_to_string(value.get("title")),
            description: first_present_string(value, &["description", "note"]).unwrap_or_default(),
            status: first_present_string(value, &["status"])
                .unwrap_or_else(default_task_status)
                .to_uppercase(),
            priority: first_present_string(value, &["priority"])
                .unwrap_or_else(default_task_priority)
                .to_uppercase(),
            assigned_to: value_to_string(value.get("assignedTo")),
            assigned_to_name: first_present_string(value, &["assignedToName", "assignedName"])
                .unwrap_or_default(),
            created_at: value_to_string(value.get("createdAt")),
            updated_at: value_to_string(value.get("updatedAt")),
            version: value.get("version").and_then(parse_i64_value).unwrap_or(1),
        }
    }
}

/// Authenticated staff user profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserProfileModel {
    /// Unique user ID.
    #[serde(default)]
    pub id: String,
    /// Staff full name or username.
    #[serde(default)]
    pub name: String,
    /// Staff email address.
    #[serde(default)]
    pub email: String,
    /// Human-readable role label.
    #[serde(default = "default_user_role")]
    pub role: String,
    /// Machine role code (e.g. `"HOUSEKEEPING"`).
    #[serde(default)]
    pub role_code: String,
    /// Active hotel ID.
    #[serde(default)]
    pub hotel_id: String,
    /// Active hotel name.
    #[serde(default)]
    pub hotel_name: String,
}

fn default_user_role() -> String {
    "Nhân viên buồng phòng".to_owned()
}

impl Default for UserProfileModel {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            email: String::new(),
            role: default_user_role(),
            role_code: String::new(),
            hotel_id: String::new(),
            hotel_name: String::new(),
        }
    }
}

impl UserProfileModel {
    /// Parses a [`UserProfileModel`] from a raw JSON object, handling nested `activeRole`.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let mut detected_role = default_user_role();
        let mut role_code = String::new();

        if let Some(role_obj) = value.get("activeRole").and_then(Value::as_object) {
            role_code = first_present_in_map(role_obj, &["code", "baseRoleCode"]).unwrap_or_default();
            if let Some(name) = first_present_in_map(role_obj, &["name"]) {
                detected_role = name;
            }
        } else if let Some(role_val) = optional_present_string(value.get("role")) {
            detected_role = role_val;
        }

        Self {
            id: first_present_string(value, &["id", "_id"]).unwrap_or_default(),
            email: value_to_string(value.get("email")),
            name: first_present_string(value, &["name", "fullName", "username"])
                .unwrap_or_default(),
            role: detected_role,
            role_code,
            hotel_id: value_to_string(value.get("hotelId")),
            hotel_name: value_to_string(value.get("hotelName")),
        }
    }
}

/// Inspection state for an individual room setup checklist item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SetupItemStatus {
    /// Item has not been checked yet.
    #[default]
    Unchecked,
    /// Item is present and passes inspection.
    Ok,
    /// Item is missing or needs replenishment.
    Missing,
}

impl SetupItemStatus {
    /// Parses a status string case-insensitively, defaulting to [`SetupItemStatus::Unchecked`].
    #[must_use]
    pub fn from_str_lossy(value: Option<&str>) -> Self {
        match value.map(str::to_lowercase).as_deref() {
            Some("ok") => Self::Ok,
            Some("missing") => Self::Missing,
            _ => Self::Unchecked,
        }
    }

    /// Returns the canonical lowercase string name matching Flutter's `Enum.name`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unchecked => "unchecked",
            Self::Ok => "ok",
            Self::Missing => "missing",
        }
    }
}

/// Standard room setup amenity/item definition.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupProductModel {
    /// Unique product identifier.
    pub id: String,
    /// Display name of the item.
    pub name: String,
    /// Category label (e.g. `"Khăn & Đồ vải"`).
    #[serde(default = "default_setup_category")]
    pub category: String,
    /// Standard required quantity per room.
    #[serde(default = "default_setup_quantity")]
    pub quantity: i32,
    /// Unit of measure (e.g. `"cái"`, `"bộ"`, `"chai"`).
    #[serde(default = "default_setup_unit")]
    pub unit: String,
    /// Whether this item is active in the hotel's checklist.
    #[serde(default = "default_true")]
    pub is_active: bool,
}

fn default_setup_category() -> String {
    "Tiện nghi phòng".to_owned()
}

const fn default_setup_quantity() -> i32 {
    1
}

fn default_setup_unit() -> String {
    "cái".to_owned()
}

const fn default_true() -> bool {
    true
}

impl SetupProductModel {
    /// Formats quantity and unit for display (e.g. `"2 cái"`).
    #[must_use]
    pub fn quantity_label(&self) -> String {
        if self.quantity > 0 {
            format!("{} {}", self.quantity, self.unit)
        } else {
            self.unit.clone()
        }
    }

    /// Parses a [`SetupProductModel`] from a raw JSON value with Flutter defaults.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        Self {
            id: value_to_string(value.get("id")),
            name: value_to_string(value.get("name")),
            category: optional_present_string(value.get("category"))
                .unwrap_or_else(default_setup_category),
            quantity: value
                .get("quantity")
                .and_then(parse_i32_value)
                .unwrap_or(1),
            unit: optional_present_string(value.get("unit")).unwrap_or_else(default_setup_unit),
            is_active: value
                .get("isActive")
                .and_then(Value::as_bool)
                .unwrap_or(true),
        }
    }
}

/// Check state recorded for a single setup product during room inspection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupItemCheckState {
    /// Referenced [`SetupProductModel::id`].
    pub product_id: String,
    /// Inspection result.
    #[serde(default)]
    pub status: SetupItemStatus,
    /// Optional staff note for this item.
    #[serde(default)]
    pub note: String,
}

impl SetupItemCheckState {
    /// Returns `true` when the item has been marked either [`SetupItemStatus::Ok`] or [`SetupItemStatus::Missing`].
    #[must_use]
    pub const fn is_reviewed(&self) -> bool {
        !matches!(self.status, SetupItemStatus::Unchecked)
    }

    /// Parses a [`SetupItemCheckState`] from a raw JSON value.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let status_str = optional_present_string(value.get("status"));
        Self {
            product_id: value_to_string(value.get("productId")),
            status: SetupItemStatus::from_str_lossy(status_str.as_deref()),
            note: value_to_string(value.get("note")),
        }
    }
}

/// In-progress room setup checklist draft persisted locally per room.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSetupDraft {
    /// Per-product check states keyed by product ID.
    #[serde(default)]
    pub checks: BTreeMap<String, SetupItemCheckState>,
    /// Overall room setup note.
    #[serde(default)]
    pub note: String,
}

impl RoomSetupDraft {
    /// Counts how many active products have been reviewed in this draft.
    #[must_use]
    pub fn reviewed_count_for(&self, active_products: &[SetupProductModel]) -> usize {
        active_products
            .iter()
            .filter(|product| {
                self.checks
                    .get(&product.id)
                    .is_some_and(SetupItemCheckState::is_reviewed)
            })
            .count()
    }

    /// Parses a [`RoomSetupDraft`] from a raw JSON value.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let mut checks = BTreeMap::new();
        if let Some(raw_checks) = value.get("checks").and_then(Value::as_object) {
            for (key, item_val) in raw_checks {
                if item_val.is_object() {
                    checks.insert(key.clone(), SetupItemCheckState::from_json_value(item_val));
                }
            }
        }
        Self {
            checks,
            note: value_to_string(value.get("note")),
        }
    }
}

/// Completed room setup inspection summary record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSetupRecord {
    /// Room ID.
    pub room_id: String,
    /// Display room number.
    pub room_number: String,
    /// Staff member who completed the inspection.
    pub checked_by: String,
    /// ISO-8601 timestamp when the inspection completed.
    pub checked_at: String,
    /// Total number of inspected items.
    pub total_items: i32,
    /// Count of items marked OK.
    pub ok_count: i32,
    /// Count of items marked missing.
    pub missing_count: i32,
    /// Names or labels of missing items.
    #[serde(default)]
    pub missing_items: Vec<String>,
    /// Optional overall note.
    #[serde(default)]
    pub note: String,
}

impl RoomSetupRecord {
    /// Returns `true` when zero items are missing and every item is marked OK.
    #[must_use]
    pub const fn is_fully_ok(&self) -> bool {
        self.missing_count == 0 && self.ok_count == self.total_items
    }

    /// Parses a [`RoomSetupRecord`] from a raw JSON value.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let missing_items = value
            .get("missingItems")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|item| value_to_string(Some(item)))
                    .collect()
            })
            .unwrap_or_default();

        Self {
            room_id: value_to_string(value.get("roomId")),
            room_number: value_to_string(value.get("roomNumber")),
            checked_by: value_to_string(value.get("checkedBy")),
            checked_at: value_to_string(value.get("checkedAt")),
            total_items: value
                .get("totalItems")
                .and_then(parse_i32_value)
                .unwrap_or(0),
            ok_count: value.get("okCount").and_then(parse_i32_value).unwrap_or(0),
            missing_count: value
                .get("missingCount")
                .and_then(parse_i32_value)
                .unwrap_or(0),
            missing_items,
            note: value_to_string(value.get("note")),
        }
    }
}

pub(crate) fn value_to_string(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

pub(crate) fn optional_present_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

pub(crate) fn first_present_string(value: &Value, keys: &[&str]) -> Option<String> {
    let map = value.as_object()?;
    first_present_in_map(map, keys)
}

fn first_present_in_map(map: &Map<String, Value>, keys: &[&str]) -> Option<String> {
    for key in keys {
        if let Some(val) = optional_present_string(map.get(*key)) {
            return Some(val);
        }
    }
    None
}

fn first_non_empty_string(value: &Value, keys: &[&str]) -> Option<String> {
    let map = value.as_object()?;
    for key in keys {
        if let Some(val) = optional_present_string(map.get(*key)).filter(|s| !s.is_empty()) {
            return Some(val);
        }
    }
    None
}

fn parse_u16_value(value: &Value) -> Option<u16> {
    match value {
        Value::Number(n) => n.as_u64().and_then(|v| u16::try_from(v).ok()),
        Value::String(s) => s.trim().parse::<u16>().ok(),
        _ => None,
    }
}

fn parse_i32_value(value: &Value) -> Option<i32> {
    match value {
        Value::Number(n) => n.as_i64().and_then(|v| i32::try_from(v).ok()),
        Value::String(s) => s.trim().parse::<i32>().ok(),
        _ => None,
    }
}

fn parse_i64_value(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn api_response_parses_status_and_unwraps_data() {
        let payload = json!({
            "statusCode": "201",
            "message": "Created",
            "data": { "id": "room-1", "roomNumber": "305" }
        });

        let parsed = ApiResponse::from_json_value(&payload, |v| Some(RoomModel::from_json_value(v)));
        assert!(parsed.success);
        assert_eq!(parsed.status_code, 201);
        assert_eq!(parsed.message, "Created");
        assert_eq!(
            parsed.data.as_ref().map(|r| r.room_number.as_str()),
            Some("305")
        );
    }

    #[test]
    fn auth_response_handles_aliases() {
        let payload = json!({
            "access_token": "jwt-abc",
            "refresh_token": "ref-xyz",
            "hotelId": "h1",
            "hotelName": "Grand Hotel",
            "name": "Nguyen Van A",
            "role": "HOUSEKEEPING"
        });

        let auth = AuthResponse::from_json_value(&payload);
        assert_eq!(auth.access_token, "jwt-abc");
        assert_eq!(auth.refresh_token, "ref-xyz");
        assert_eq!(auth.hotel_id, "h1");
        assert_eq!(auth.hotel_name, "Grand Hotel");
        assert_eq!(auth.staff_name, "Nguyen Van A");
        assert_eq!(auth.staff_role, "HOUSEKEEPING");
    }

    #[test]
    fn login_request_normalizes_payload() {
        let req = LoginRequest::new("  Staff@Hotel.COM ", "  secret123 ", "  hotel-1 ");
        let payload = req.to_payload_json();
        assert_eq!(payload["email"], "staff@hotel.com");
        assert_eq!(payload["password"], "secret123");
        assert_eq!(payload["hotelId"], "hotel-1");

        let req_no_hotel = LoginRequest::new("a@b.com", "pw", "");
        let payload2 = req_no_hotel.to_payload_json();
        assert!(payload2.get("hotelId").is_none());
    }

    #[test]
    fn room_model_parses_fallback_keys_and_task_id_from_room_id() {
        let payload = json!({
            "id": "task-99",
            "roomId": "room-99",
            "number": "402",
            "roomFloor": 4,
            "status": "processing",
            "roomTypeName": "Deluxe",
            "cleaningStatus": "DIRTY",
            "version": "3",
            "priority": "urgent",
            "assignedName": "Lan",
            "note": "Check minibar"
        });

        let room = RoomModel::from_json_value(&payload);
        assert_eq!(room.id, "task-99");
        assert_eq!(room.room_number, "402");
        assert_eq!(room.floor, "4");
        assert_eq!(room.status, "PROCESSING");
        assert_eq!(room.room_type, "Deluxe");
        assert_eq!(room.clean_status, "DIRTY");
        assert_eq!(room.version, 3);
        assert_eq!(room.task_id.as_deref(), Some("task-99"));
        assert_eq!(room.priority.as_deref(), Some("URGENT"));
        assert_eq!(room.assigned_to_name.as_deref(), Some("Lan"));
        assert_eq!(room.description.as_deref(), Some("Check minibar"));

        let serialized = room.to_json_value();
        assert_eq!(serialized["roomId"], "task-99");
        assert_eq!(serialized["roomNumber"], "402");
    }

    #[test]
    fn task_model_parses_and_uppercases_status_and_priority() {
        let payload = json!({
            "_id": "t-1",
            "roomId": "r-1",
            "roomNumber": "101",
            "title": "Dọn phòng",
            "note": "Khách check-out",
            "status": "in_progress",
            "priority": "high",
            "assignedName": "Minh",
            "version": "5"
        });

        let task = TaskModel::from_json_value(&payload);
        assert_eq!(task.id, "t-1");
        assert_eq!(task.room_id, "r-1");
        assert_eq!(task.description, "Khách check-out");
        assert_eq!(task.status, "IN_PROGRESS");
        assert_eq!(task.priority, "HIGH");
        assert_eq!(task.assigned_to_name, "Minh");
        assert_eq!(task.version, 5);
    }

    #[test]
    fn user_profile_extracts_active_role() {
        let payload = json!({
            "_id": "u-1",
            "email": "hk@vietsage.com",
            "fullName": "Tran Thi B",
            "activeRole": {
                "code": "HOUSEKEEPING",
                "name": "Buồng phòng"
            },
            "hotelId": "h-1",
            "hotelName": "VietSage"
        });

        let profile = UserProfileModel::from_json_value(&payload);
        assert_eq!(profile.id, "u-1");
        assert_eq!(profile.name, "Tran Thi B");
        assert_eq!(profile.role, "Buồng phòng");
        assert_eq!(profile.role_code, "HOUSEKEEPING");
    }

    #[test]
    fn setup_models_roundtrip_and_helpers() {
        let product = SetupProductModel::from_json_value(&json!({
            "id": "towel_bath",
            "name": "Khăn tắm lớn",
            "category": "Khăn & Đồ vải",
            "quantity": "2",
            "unit": "cái"
        }));
        assert_eq!(product.quantity_label(), "2 cái");
        assert!(product.is_active);

        let draft = RoomSetupDraft::from_json_value(&json!({
            "checks": {
                "towel_bath": { "productId": "towel_bath", "status": "ok", "note": "" }
            },
            "note": "Đầy đủ"
        }));
        assert_eq!(draft.reviewed_count_for(&[product]), 1);

        let record = RoomSetupRecord::from_json_value(&json!({
            "roomId": "r-1",
            "roomNumber": "201",
            "checkedBy": "Lan",
            "checkedAt": "2026-01-01T10:00:00Z",
            "totalItems": 16,
            "okCount": 16,
            "missingCount": 0,
            "missingItems": []
        }));
        assert!(record.is_fully_ok());
    }
}
