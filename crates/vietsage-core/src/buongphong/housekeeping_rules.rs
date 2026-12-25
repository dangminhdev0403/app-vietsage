//! Housekeeping room/task status rules, role mapping, and sorting/filtering helpers.

use std::cmp::Ordering;

use super::models::RoomModel;

/// Task statuses that are considered eligible for completion workflows.
pub const COMPLETABLE_STATUSES: &[&str] = &["QUEUED", "CLAIMED", "IN_PROGRESS", "PROCESSING"];

/// Returns `true` if `status` is one of [`COMPLETABLE_STATUSES`] (case-insensitive).
#[must_use]
pub fn is_completable_status(status: &str) -> bool {
    let upper = status.trim().to_uppercase();
    COMPLETABLE_STATUSES.contains(&upper.as_str())
}

/// Checks whether a housekeeping task can be completed given the room status and task status.
///
/// Mirrors the exact logic in Flutter's `HousekeepingRules.canComplete`:
/// - `room_status` must be `Some("PROCESSING")`
/// - `task_status` must not be `Some("BLOCKED")`
#[must_use]
pub fn can_complete(room_status: Option<&str>, task_status: Option<&str>) -> bool {
    if room_status != Some("PROCESSING") {
        return false;
    }
    if task_status == Some("BLOCKED") {
        return false;
    }
    true
}

/// Returns `true` when `room` currently needs cleaning.
///
/// Mirrors `QrRoomMatcher.isRoomNeedingClean` in the Flutter reference app.
#[must_use]
pub fn is_room_needing_clean(room: &RoomModel) -> bool {
    !matches!(
        room.status.to_uppercase().as_str(),
        "AVAILABLE" | "COMPLETED" | "OCCUPIED" | "CANCELLED" | "CLEAN"
    )
}

/// Maps a backend role code to its Vietnamese display label.
///
/// Mirrors `ApiClient.mapRoleCodeToVietnamese` in the Flutter reference app.
#[must_use]
pub fn map_role_code_to_vietnamese(code: Option<&str>) -> &'static str {
    let Some(raw) = code else {
        return "Nhân viên buồng phòng";
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return "Nhân viên buồng phòng";
    }
    let upper = trimmed.to_uppercase();
    if upper.contains("HOUSEKEEPING")
        || upper.contains("BUONG_PHONG")
        || upper.contains("BUONGPHONG")
    {
        return "Nhân viên buồng phòng";
    }
    if upper.contains("SERVICE")
        || upper.contains("PHUC_VU")
        || upper.contains("PHUCVU")
        || upper.contains("WAITER")
        || upper.contains("STAFF")
    {
        return "Nhân viên phục vụ";
    }
    if upper.contains("RECEPTION") || upper.contains("LE_TAN") || upper.contains("LETAN") {
        return "Nhân viên lễ tân";
    }
    "Nhân viên buồng phòng"
}

/// Returns a Vietnamese display label for a room status code.
#[must_use]
pub fn room_status_label(status: &str) -> &'static str {
    match status.trim().to_uppercase().as_str() {
        "AVAILABLE" | "CLEAN" => "Sẵn sàng",
        "OCCUPIED" => "Đang có khách",
        "DIRTY" | "PENDING" | "QUEUED" => "Chờ dọn",
        "CLAIMED" => "Đã nhận dọn",
        "PROCESSING" | "IN_PROGRESS" | "CLEANING" => "Đang dọn",
        "BLOCKED" => "Tạm dừng",
        "COMPLETED" => "Đã dọn xong",
        "MAINTENANCE" | "OUT_OF_ORDER" => "Bảo trì",
        "CANCELLED" => "Đã hủy",
        _ => "Khác",
    }
}

/// Returns a Vietnamese display label for a housekeeping task status code.
#[must_use]
pub fn task_status_label(status: &str) -> &'static str {
    match status.trim().to_uppercase().as_str() {
        "PENDING" | "QUEUED" => "Chờ xử lý",
        "CLAIMED" => "Đã nhận",
        "IN_PROGRESS" | "PROCESSING" => "Đang thực hiện",
        "BLOCKED" => "Bị chặn",
        "COMPLETED" => "Hoàn thành",
        "CANCELLED" => "Đã hủy",
        _ => "Không xác định",
    }
}

/// Returns a numeric sort rank for task priority (lower value = higher urgency).
#[must_use]
pub fn priority_rank(priority: Option<&str>) -> u8 {
    match priority
        .map(|s| s.trim().to_uppercase())
        .as_deref()
    {
        Some("URGENT" | "CRITICAL") => 0,
        Some("HIGH") => 1,
        Some("NORMAL" | "MEDIUM") | None => 2,
        Some("LOW") => 3,
        _ => 2,
    }
}

/// Filters `rooms` down to only rooms that currently need cleaning.
#[must_use]
pub fn filter_rooms_needing_clean(rooms: &[RoomModel]) -> Vec<RoomModel> {
    rooms
        .iter()
        .filter(|room| is_room_needing_clean(room))
        .cloned()
        .collect()
}

/// Sorts rooms for housekeeping execution: highest priority first, then natural room number order.
pub fn sort_rooms_for_housekeeping(rooms: &mut [RoomModel]) {
    rooms.sort_by(|a, b| {
        let prio_cmp = priority_rank(a.priority.as_deref()).cmp(&priority_rank(b.priority.as_deref()));
        if prio_cmp != Ordering::Equal {
            return prio_cmp;
        }
        compare_room_numbers(&a.room_number, &b.room_number)
    });
}

fn compare_room_numbers(a: &str, b: &str) -> Ordering {
    let a_num = a.trim().parse::<u64>();
    let b_num = b.trim().parse::<u64>();
    match (a_num, b_num) {
        (Ok(na), Ok(nb)) => na.cmp(&nb),
        _ => a.cmp(b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn can_complete_matches_flutter_rules() {
        assert!(can_complete(Some("PROCESSING"), None));
        assert!(can_complete(Some("PROCESSING"), Some("IN_PROGRESS")));
        assert!(can_complete(Some("PROCESSING"), Some("CLAIMED")));
        assert!(!can_complete(Some("PROCESSING"), Some("BLOCKED")));
        assert!(!can_complete(Some("DIRTY"), Some("IN_PROGRESS")));
        assert!(!can_complete(Some("AVAILABLE"), None));
        assert!(!can_complete(None, None));
    }

    #[test]
    fn completable_statuses_are_recognized() {
        assert!(is_completable_status("QUEUED"));
        assert!(is_completable_status("claimed"));
        assert!(is_completable_status("IN_PROGRESS"));
        assert!(is_completable_status("PROCESSING"));
        assert!(!is_completable_status("BLOCKED"));
        assert!(!is_completable_status("COMPLETED"));
    }

    #[test]
    fn room_needing_clean_excludes_clean_and_occupied_states() {
        let mut room = RoomModel {
            id: "1".to_owned(),
            room_number: "101".to_owned(),
            status: "DIRTY".to_owned(),
            ..RoomModel::default()
        };
        assert!(is_room_needing_clean(&room));

        for non_clean_need in ["AVAILABLE", "COMPLETED", "OCCUPIED", "CANCELLED", "CLEAN"] {
            room.status = non_clean_need.to_owned();
            assert!(!is_room_needing_clean(&room), "failed for {non_clean_need}");
        }

        room.status = "processing".to_owned();
        assert!(is_room_needing_clean(&room));
    }

    #[test]
    fn role_code_mapping_matches_flutter() {
        assert_eq!(map_role_code_to_vietnamese(None), "Nhân viên buồng phòng");
        assert_eq!(
            map_role_code_to_vietnamese(Some("null")),
            "Nhân viên buồng phòng"
        );
        assert_eq!(
            map_role_code_to_vietnamese(Some("HOUSEKEEPING")),
            "Nhân viên buồng phòng"
        );
        assert_eq!(
            map_role_code_to_vietnamese(Some("ROLE_PHUC_VU")),
            "Nhân viên phục vụ"
        );
        assert_eq!(
            map_role_code_to_vietnamese(Some("RECEPTIONIST")),
            "Nhân viên lễ tân"
        );
    }

    #[test]
    fn sorting_orders_by_priority_then_numeric_room_number() {
        let mut rooms = vec![
            RoomModel {
                id: "1".to_owned(),
                room_number: "1002".to_owned(),
                priority: Some("NORMAL".to_owned()),
                ..RoomModel::default()
            },
            RoomModel {
                id: "2".to_owned(),
                room_number: "205".to_owned(),
                priority: Some("URGENT".to_owned()),
                ..RoomModel::default()
            },
            RoomModel {
                id: "3".to_owned(),
                room_number: "301".to_owned(),
                priority: Some("NORMAL".to_owned()),
                ..RoomModel::default()
            },
            RoomModel {
                id: "4".to_owned(),
                room_number: "102".to_owned(),
                priority: Some("HIGH".to_owned()),
                ..RoomModel::default()
            },
        ];

        sort_rooms_for_housekeeping(&mut rooms);
        let ordered: Vec<&str> = rooms.iter().map(|r| r.room_number.as_str()).collect();
        assert_eq!(ordered, vec!["205", "102", "301", "1002"]);
    }
}
