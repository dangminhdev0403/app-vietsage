//! QR code room matching, room number normalization, and backend QR response unwrapping.
//!
//! Direct port of Flutter's `QrRoomMatcher` with all 6 matching tiers preserved.

use std::sync::LazyLock;

use regex::Regex;
use reqwest::Url;
use serde_json::{Map, Value};

use super::housekeeping_rules::is_room_needing_clean as rules_is_room_needing_clean;
use super::models::RoomModel;

const ID_KEYS: &[&str] = &["roomId", "room_id", "id", "_id"];
const NUMBER_KEYS: &[&str] = &[
    "roomNumber",
    "room_number",
    "roomNo",
    "room_no",
    "room",
    "number",
    "roomCode",
    "code",
    "name",
];

static LEADING_ROOM_PREFIX: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:phòng|phong|room|rm)\s*[:#.\-]?\s*").ok());

static EXPLICIT_ROOM_PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)(?:phòng|phong|room|rm|p\.?|r\.?)\s*[:#\-]?\s*([a-zA-Z0-9][a-zA-Z0-9\-]{0,15})")
        .ok()
});

static WHITESPACE_PATTERN: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\s+").ok());

static NON_ALNUM_PATTERN: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"[^a-zA-Z0-9]+").ok());

static VALID_ROOM_CODE_PATTERN: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"^[A-Z0-9\-]+$").ok());

/// Returns `true` when `room` currently needs cleaning.
#[must_use]
pub fn is_room_needing_clean(room: &RoomModel) -> bool {
    rules_is_room_needing_clean(room)
}

/// Normalizes a raw room label (e.g. `"Phòng 305"`, `"P.305"`, `"rm-201"`) to `"305"` / `"201"`.
#[must_use]
pub fn normalize_room_number(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let step1 = match LEADING_ROOM_PREFIX.as_ref() {
        Some(re) => re.replace(trimmed, "").trim().to_owned(),
        None => trimmed.to_owned(),
    };

    let step2 = strip_leading_short_prefix(&step1).trim().to_owned();

    let step3 = match WHITESPACE_PATTERN.as_ref() {
        Some(re) => re.replace_all(&step2, "").into_owned(),
        None => step2.split_whitespace().collect::<String>(),
    };

    step3.to_uppercase()
}

/// Strips a leading `p`/`r` short prefix (`^[pr][.\-:\s]*(?=\d)` case-insensitive)
/// without relying on regex lookahead.
fn strip_leading_short_prefix(s: &str) -> &str {
    let mut chars = s.char_indices();
    let Some((_, first)) = chars.next() else {
        return s;
    };
    if !matches!(first, 'p' | 'P' | 'r' | 'R') {
        return s;
    }

    for (idx, ch) in chars {
        if matches!(ch, '.' | '-' | ':') || ch.is_whitespace() {
            continue;
        }
        if ch.is_ascii_digit() {
            return &s[idx..];
        }
        return s;
    }

    s
}

fn is_same_room_number(candidate: &str, room: &RoomModel) -> bool {
    let cand_trim = candidate.trim().to_uppercase();
    let room_trim = room.room_number.trim().to_uppercase();
    if cand_trim.is_empty() || room_trim.is_empty() || room_trim == "--" {
        return false;
    }
    if cand_trim == room_trim {
        return true;
    }

    let cand_norm = normalize_room_number(&cand_trim);
    let room_norm = normalize_room_number(&room_trim);
    !cand_norm.is_empty() && !room_norm.is_empty() && cand_norm == room_norm
}

fn find_by_id<'a>(candidate: &str, rooms: &'a [RoomModel]) -> Option<&'a RoomModel> {
    let clean = candidate.trim();
    if clean.is_empty() {
        return None;
    }
    let lower = clean.to_lowercase();
    rooms
        .iter()
        .find(|r| !r.id.is_empty() && r.id.to_lowercase() == lower)
}

fn find_by_number<'a>(candidate: &str, rooms: &'a [RoomModel]) -> Option<&'a RoomModel> {
    let clean = candidate.trim();
    if clean.is_empty() {
        return None;
    }
    rooms.iter().find(|r| is_same_room_number(clean, r))
}

/// Matches `raw_content` from a QR scan against `rooms` (such as rooms currently needing cleaning).
///
/// Evaluates 6 tiers in order:
/// 1. Exact room ID match
/// 2. Structured JSON payload (`room`, `data`, `data.room`, or root)
/// 3. URL query parameters and reversed path segments
/// 4. Explicit room label inside free-form text (e.g. `"Phòng 305"`, `"P305"`)
/// 5. Whole string as a room number
/// 6. Standalone delimited alphanumeric tokens (long IDs `>= 6` chars first, then room numbers)
#[must_use]
pub fn match_room_in_list<'a>(raw_content: &str, rooms: &'a [RoomModel]) -> Option<&'a RoomModel> {
    let content = raw_content.trim();
    if content.is_empty() || rooms.is_empty() {
        return None;
    }

    // Tier 1: Exact room ID match.
    if let Some(exact_id) = find_by_id(content, rooms) {
        return Some(exact_id);
    }

    // Tier 2: Structured JSON payload.
    if content.starts_with('{') && content.ends_with('}') {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(content) {
            if let Some(matched) = match_from_json_map(&map, rooms) {
                return Some(matched);
            }
        }
    }

    // Tier 3: URL query parameters and path segments.
    if let Some(url) = try_parse_url_or_relative(content) {
        let query_pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();

        for key in ID_KEYS {
            if let Some(val) = get_query_param_ignore_case(&query_pairs, key) {
                if let Some(by_id) = find_by_id(val, rooms) {
                    return Some(by_id);
                }
            }
        }
        for key in NUMBER_KEYS {
            if let Some(val) = get_query_param_ignore_case(&query_pairs, key) {
                if let Some(by_num) = find_by_number(val, rooms) {
                    return Some(by_num);
                }
            }
        }

        if let Some(segments) = url.path_segments() {
            let collected: Vec<&str> = segments.collect();
            for segment in collected.into_iter().rev() {
                let decoded = percent_decode(segment);
                let trimmed = decoded.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Some(by_id) = find_by_id(trimmed, rooms) {
                    return Some(by_id);
                }
                if let Some(by_num) = find_by_number(trimmed, rooms) {
                    return Some(by_num);
                }
            }
        }
    }

    // Tier 4: Explicit room label inside free-form text (e.g. "Phòng 305", "P305").
    if let Some(re) = EXPLICIT_ROOM_PATTERN.as_ref() {
        for captures in re.captures_iter(content) {
            if let Some(captured) = captures.get(1) {
                if let Some(by_num) = find_by_number(captured.as_str(), rooms) {
                    return Some(by_num);
                }
            }
        }
    }

    // Tier 5: Whole string as room number (e.g. "305", "P.305").
    if let Some(whole_num) = find_by_number(content, rooms) {
        return Some(whole_num);
    }

    // Tier 6: Standalone delimited tokens (avoids partial digit matches like "30500" -> "305").
    let tokens: Vec<&str> = match NON_ALNUM_PATTERN.as_ref() {
        Some(re) => re.split(content).filter(|t| !t.is_empty()).collect(),
        None => content
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect(),
    };

    for token in &tokens {
        if token.len() >= 6 {
            if let Some(by_id) = find_by_id(token, rooms) {
                return Some(by_id);
            }
        }
    }

    for token in &tokens {
        if let Some(by_num) = find_by_number(token, rooms) {
            return Some(by_num);
        }
    }

    None
}

fn match_from_json_map<'a>(
    map: &Map<String, Value>,
    rooms: &'a [RoomModel],
) -> Option<&'a RoomModel> {
    let mut candidates: Vec<&Map<String, Value>> = vec![map];
    if let Some(room_obj) = map.get("room").and_then(Value::as_object) {
        candidates.push(room_obj);
    }
    if let Some(data_obj) = map.get("data").and_then(Value::as_object) {
        candidates.push(data_obj);
        if let Some(inner_room) = data_obj.get("room").and_then(Value::as_object) {
            candidates.push(inner_room);
        }
    }

    for candidate in candidates {
        for key in ID_KEYS {
            if let Some(val) = json_scalar_string(candidate.get(*key)) {
                if !val.is_empty() {
                    if let Some(by_id) = find_by_id(&val, rooms) {
                        return Some(by_id);
                    }
                }
            }
        }
        for key in NUMBER_KEYS {
            if let Some(val) = json_scalar_string(candidate.get(*key)) {
                if !val.is_empty() {
                    if let Some(by_num) = find_by_number(&val, rooms) {
                        return Some(by_num);
                    }
                }
            }
        }
    }

    None
}

/// Extracts a probable room number (e.g. `"305"`) from QR content for server lookup
/// when no local room matched.
#[must_use]
pub fn extract_room_number_candidate(raw_content: &str) -> Option<String> {
    let content = raw_content.trim();
    if content.is_empty() {
        return None;
    }

    if content.starts_with('{') && content.ends_with('}') {
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(content) {
            for key in NUMBER_KEYS {
                if let Some(val) = json_scalar_string(map.get(*key)) {
                    let trimmed = val.trim();
                    if !trimmed.is_empty() {
                        return Some(normalize_room_number(trimmed));
                    }
                }
            }
        }
    }

    if let Some(url) = try_parse_url_or_relative(content) {
        let query_pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        if !query_pairs.is_empty() {
            for key in NUMBER_KEYS {
                if let Some(val) = get_query_param_ignore_case(&query_pairs, key) {
                    return Some(normalize_room_number(val));
                }
            }
        }
    }

    if let Some(re) = EXPLICIT_ROOM_PATTERN.as_ref() {
        if let Some(captures) = re.captures(content) {
            if let Some(captured) = captures.get(1) {
                let text = captured.as_str();
                if text.chars().any(|c| c.is_ascii_digit()) {
                    return Some(normalize_room_number(text));
                }
            }
        }
    }

    if !content.contains('/') && !content.contains("://") {
        let normalized = normalize_room_number(content);
        let is_valid_code = VALID_ROOM_CODE_PATTERN
            .as_ref()
            .is_some_and(|re| re.is_match(&normalized));
        if !normalized.is_empty()
            && normalized.len() <= 6
            && is_valid_code
            && normalized.chars().any(|c| c.is_ascii_digit())
        {
            return Some(normalized);
        }
    }

    None
}

/// Extracts the last path segment token from a room QR URL (e.g. `/g/<token>` or `/rooms/<token>`),
/// or `None` if `raw_content` is not a URL with a scheme and non-empty path segments.
#[must_use]
pub fn extract_qr_token_from_url(raw_content: &str) -> Option<String> {
    let content = raw_content.trim();
    let url = Url::parse(content).ok()?;
    let mut segments = url.path_segments()?;
    let last_segment = segments.rfind(|s| !s.trim().is_empty())?;
    let decoded = percent_decode(last_segment);
    let trimmed = decoded.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// Safely unwraps a [`RoomModel`] from backend response shapes:
/// flat `{id, roomNumber}`, `{room: {...}}`, `{data: {...}}`, or `{data: {room: {...}}}`.
#[must_use]
pub fn unwrap_room_response(data: Option<&Value>) -> Option<RoomModel> {
    let root = data?.as_object()?;

    let room_json = if let Some(room_obj) = root.get("room").and_then(Value::as_object) {
        room_obj
    } else if let Some(inner_obj) = root.get("data").and_then(Value::as_object) {
        if let Some(inner_room) = inner_obj.get("room").and_then(Value::as_object) {
            inner_room
        } else {
            inner_obj
        }
    } else {
        root
    };

    let has_room_hint = ["roomNumber", "number", "roomId", "id", "_id"]
        .iter()
        .any(|k| room_json.get(*k).is_some_and(|v| !v.is_null()));
    if !has_room_hint {
        return None;
    }

    let room = RoomModel::from_json_value(&Value::Object(room_json.clone()));
    if room.id.is_empty() && (room.room_number.is_empty() || room.room_number == "--") {
        return None;
    }
    Some(room)
}

/// Merges a room returned from QR/server lookup with its active cleaning task metadata
/// from `rooms_to_clean` if a matching room exists.
#[must_use]
pub fn merge_with_cleaning_room(fetched: &RoomModel, rooms_to_clean: &[RoomModel]) -> RoomModel {
    let existing = rooms_to_clean.iter().find(|r| {
        (!fetched.id.is_empty() && r.id == fetched.id)
            || is_same_room_number(&fetched.room_number, r)
    });

    let Some(existing) = existing else {
        return fetched.clone();
    };

    let status = if is_room_needing_clean(fetched) {
        fetched.status.clone()
    } else {
        existing.status.clone()
    };

    let mut merged = existing.clone();
    if !fetched.id.is_empty() {
        merged.id = fetched.id.clone();
    }
    if !fetched.room_number.is_empty() && fetched.room_number != "--" {
        merged.room_number = fetched.room_number.clone();
    }
    if !fetched.floor.is_empty() {
        merged.floor = fetched.floor.clone();
    }
    if !fetched.room_type.is_empty() && fetched.room_type != "Tiêu chuẩn" {
        merged.room_type = fetched.room_type.clone();
    }
    merged.status = status;
    if !fetched.updated_at.is_empty() {
        merged.updated_at = fetched.updated_at.clone();
    }
    if fetched.task_id.is_some() {
        merged.task_id = fetched.task_id.clone();
    }
    if fetched.task_status.is_some() {
        merged.task_status = fetched.task_status.clone();
    }
    if fetched.priority.is_some() {
        merged.priority = fetched.priority.clone();
    }
    if fetched.assigned_to.is_some() {
        merged.assigned_to = fetched.assigned_to.clone();
    }
    if let Some(name) = fetched.assigned_to_name.as_deref().filter(|s| !s.is_empty()) {
        merged.assigned_to_name = Some(name.to_owned());
    }
    if let Some(desc) = fetched.description.as_deref().filter(|s| !s.is_empty()) {
        merged.description = Some(desc.to_owned());
    }

    merged
}

fn try_parse_url_or_relative(content: &str) -> Option<Url> {
    if let Ok(url) = Url::parse(content) {
        return Some(url);
    }
    if content.contains('/') || content.contains('?') {
        let base = Url::parse("https://placeholder.local").ok()?;
        return base.join(content).ok();
    }
    None
}

fn get_query_param_ignore_case<'a>(
    params: &'a [(String, String)],
    key: &str,
) -> Option<&'a str> {
    let lower_key = key.to_lowercase();
    for (k, v) in params {
        if k.to_lowercase() == lower_key {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn json_scalar_string(value: Option<&Value>) -> Option<String> {
    match value {
        Some(Value::String(s)) => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::Bool(b)) => Some(b.to_string()),
        _ => None,
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample_rooms() -> Vec<RoomModel> {
        vec![
            RoomModel {
                id: "cmroom305abc".to_owned(),
                room_number: "305".to_owned(),
                floor: "3".to_owned(),
                status: "DIRTY".to_owned(),
                room_type: "Deluxe".to_owned(),
                task_id: Some("task-305".to_owned()),
                task_status: Some("QUEUED".to_owned()),
                ..RoomModel::default()
            },
            RoomModel {
                id: "cmroom102xyz".to_owned(),
                room_number: "P.102".to_owned(),
                floor: "1".to_owned(),
                status: "PROCESSING".to_owned(),
                ..RoomModel::default()
            },
        ]
    }

    #[test]
    fn normalizes_vietnamese_and_short_prefixes() {
        assert_eq!(normalize_room_number("Phòng 305"), "305");
        assert_eq!(normalize_room_number("phong: 305"), "305");
        assert_eq!(normalize_room_number("Room #204"), "204");
        assert_eq!(normalize_room_number("RM-101"), "101");
        assert_eq!(normalize_room_number("P.305"), "305");
        assert_eq!(normalize_room_number("p-305"), "305");
        assert_eq!(normalize_room_number("R 12"), "12");
        assert_eq!(normalize_room_number("Suite A"), "SUITEA");
        assert_eq!(normalize_room_number("   "), "");
    }

    #[test]
    fn matches_across_all_six_tiers() {
        let rooms = sample_rooms();

        // Tier 1: Exact ID
        assert_eq!(
            match_room_in_list("CMROOM305ABC", &rooms).map(|r| r.room_number.as_str()),
            Some("305")
        );

        // Tier 2: JSON payload (nested data.room)
        assert_eq!(
            match_room_in_list(r#"{"data":{"room":{"roomNumber":"305"}}}"#, &rooms)
                .map(|r| r.id.as_str()),
            Some("cmroom305abc")
        );

        // Tier 3: URL query & path segment
        assert_eq!(
            match_room_in_list("https://vietsage.com/g/token?room_no=P.305", &rooms)
                .map(|r| r.id.as_str()),
            Some("cmroom305abc")
        );
        assert_eq!(
            match_room_in_list("https://vietsage.com/rooms/cmroom102xyz", &rooms)
                .map(|r| r.id.as_str()),
            Some("cmroom102xyz")
        );

        // Tier 4: Explicit label in free-form text
        assert_eq!(
            match_room_in_list("Quét mã cho Phòng 305 tầng 3", &rooms).map(|r| r.id.as_str()),
            Some("cmroom305abc")
        );

        // Tier 5: Whole string room number
        assert_eq!(
            match_room_in_list("102", &rooms).map(|r| r.id.as_str()),
            Some("cmroom102xyz")
        );

        // Tier 6: Delimited token, avoiding partial digit match
        assert!(match_room_in_list("ORDER-30500", &rooms).is_none());
        assert_eq!(
            match_room_in_list("HOTEL|305|FLOOR3", &rooms).map(|r| r.id.as_str()),
            Some("cmroom305abc")
        );
    }

    #[test]
    fn extracts_room_number_candidate_and_qr_token() {
        assert_eq!(
            extract_room_number_candidate(r#"{"roomNo":"P.305"}"#).as_deref(),
            Some("305")
        );
        assert_eq!(
            extract_room_number_candidate("https://vietsage.com/g/abc?roomCode=201").as_deref(),
            Some("201")
        );
        assert_eq!(
            extract_room_number_candidate("Phòng 408").as_deref(),
            Some("408")
        );
        assert_eq!(extract_room_number_candidate("305").as_deref(), Some("305"));
        assert_eq!(
            extract_qr_token_from_url("https://vietsage.com/g/qr%20token-1/").as_deref(),
            Some("qr token-1")
        );
        assert!(extract_qr_token_from_url("not-a-url").is_none());
    }

    #[test]
    fn unwraps_and_merges_cleaning_room() {
        let wrapped = json!({
            "data": {
                "room": {
                    "id": "cmroom305abc",
                    "roomNumber": "305",
                    "status": "AVAILABLE",
                    "floor": "3"
                }
            }
        });
        let unwrapped = unwrap_room_response(Some(&wrapped));
        assert!(unwrapped.is_some());
        if let Some(fetched) = unwrapped {
            let merged = merge_with_cleaning_room(&fetched, &sample_rooms());
            // Existing DIRTY status & task_id are preserved when fetched says AVAILABLE.
            assert_eq!(merged.status, "DIRTY");
            assert_eq!(merged.task_id.as_deref(), Some("task-305"));
        }
    }
}
