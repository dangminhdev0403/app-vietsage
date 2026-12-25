//! BuongPhong module: housekeeping tasks, room API, QR room matching,
//! setup checklist, and Socket.IO realtime updates.

/// Async HTTP API client and Socket.IO realtime configuration for BuongPhong.
pub mod api;
/// Housekeeping room/task status rules, role mapping, and sorting/filtering helpers.
pub mod housekeeping_rules;
/// Data models for auth, rooms, tasks, user profiles, and setup checklists.
pub mod models;
/// QR code room matching, room number normalization, and backend QR response unwrapping.
pub mod qr_room_matcher;
/// Default room setup checklist items and JSON persistence store.
pub mod setup_checklist;

pub use api::{
    BuongPhongApiClient, CLIENT_USER_AGENT, DEFAULT_HOTEL_ID, DEFAULT_HOTEL_NAME,
    DEFAULT_ROLE_HOUSEKEEPING, DEFAULT_ROLE_SERVICE, REALTIME_ERROR_EVENT, REALTIME_EVENTS,
    REALTIME_NAMESPACE, RealtimeConnectionConfig, SOCKET_IO_PATH, SessionCredentials,
    encode_uri_component, resolve_api_path,
};
pub use housekeeping_rules::{
    COMPLETABLE_STATUSES, can_complete, filter_rooms_needing_clean, is_completable_status,
    is_room_needing_clean, map_role_code_to_vietnamese, priority_rank, room_status_label,
    sort_rooms_for_housekeeping, task_status_label,
};
pub use models::{
    ApiResponse, AuthResponse, LoginRequest, RefreshTokenRequest, RoomModel, RoomSetupDraft,
    RoomSetupRecord, SetupItemCheckState, SetupItemStatus, SetupProductModel, TaskModel,
    UserProfileModel,
};
pub use qr_room_matcher::{
    extract_qr_token_from_url, extract_room_number_candidate, match_room_in_list,
    merge_with_cleaning_room, normalize_room_number, unwrap_room_response,
};
pub use setup_checklist::{
    SETUP_CATEGORIES, SetupChecklistStore, default_products, draft_key, parse_draft_json,
    parse_products_json, parse_record_json, products_key, record_key, serialize_draft_json,
    serialize_products_json, serialize_record_json,
};
