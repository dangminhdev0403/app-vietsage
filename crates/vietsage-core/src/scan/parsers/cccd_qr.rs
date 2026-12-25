//! Parser for Vietnam CCCD (gắn chip / Thẻ Căn cước 2024), VNeID electronic
//! card QR codes, Passport pipe/MRZ/JSON QR codes, and VNeID dynamic QR detection.

use std::collections::HashMap;
use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::scan::model::{DocumentType, ScanRecord, ScanSource, ScanStatus};
use crate::scan::parsers::mrz;

/// Classification outcome of [`parse_cccd_qr`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CccdQrStatus {
    /// Successfully parsed into a structured identity [`ScanRecord`].
    Success,
    /// Detected an encrypted VNeID home-screen dynamic QR token.
    VneidEncryptedQr,
    /// Detected a malformed CCCD / Passport QR payload (logged as failed).
    MalformedDocumentQr,
    /// Payload is not an identity QR code (caller may treat as generic barcode/QR).
    Invalid,
}

/// Result returned by [`parse_cccd_qr`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CccdQrParseResult {
    /// Parse classification.
    pub status: CccdQrStatus,
    /// Structured [`ScanRecord`] when `status` is [`CccdQrStatus::Success`] or
    /// [`CccdQrStatus::MalformedDocumentQr`].
    #[serde(default)]
    pub record: Option<ScanRecord>,
    /// Optional Vietnamese diagnostic or user guidance message.
    #[serde(default)]
    pub message: Option<String>,
}

/// Result returned by [`recover_record`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoverRecordResult {
    /// Resulting record (either upgraded or unchanged).
    pub record: ScanRecord,
    /// Whether the record was modified.
    pub changed: bool,
}

/// Validates a Vietnamese CCCD number using the same structural rules used at
/// the BCA check-in boundary.  A scan may still be kept locally when this
/// fails, but its identity number must not be forwarded as if it were valid.
#[must_use]
pub fn validate_cccd_for_bca(record: &ScanRecord) -> bool {
    if record.document_type != DocumentType::Cccd {
        return true;
    }

    let cccd = record.document_number.trim();
    if cccd.len() != 12 || !cccd.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let origin = &cccd[..3];
    if !matches!(
        origin,
        "001" | "002" | "004" | "006" | "008" | "010" | "011" | "012" | "014"
            | "015" | "017" | "019" | "020" | "022" | "024" | "025" | "026" | "027"
            | "030" | "031" | "033" | "034" | "035" | "036" | "037" | "038" | "040"
            | "042" | "044" | "045" | "046" | "048" | "049" | "051" | "052" | "054"
            | "056" | "058" | "060" | "062" | "064" | "066" | "067" | "068" | "070"
            | "072" | "074" | "075" | "077" | "079" | "080" | "082" | "083" | "084"
            | "086" | "087" | "089" | "091" | "092" | "093" | "094" | "095" | "096"
    ) {
        return false;
    }

    let century_gender = cccd.as_bytes()[3] - b'0';
    let birth_year = 1900 + (i32::from(century_gender) / 2) * 100
        + cccd[4..6].parse::<i32>().unwrap_or_default();
    if birth_year > Utc::now().year() || &cccd[6..] == "000000" {
        return false;
    }

    if let Some(year) = parse_record_birth_year(&record.date_of_birth)
        && year != birth_year
    {
        return false;
    }
    if let Some(is_male) = normalize_bca_gender(&record.gender)
        && is_male != (century_gender % 2 == 0)
    {
        return false;
    }
    true
}

fn parse_record_birth_year(value: &str) -> Option<i32> {
    let normalized = format_date_flexible(value);
    normalized
        .split('/')
        .nth(2)
        .and_then(|year| year.parse::<i32>().ok())
}

fn normalize_bca_gender(value: &str) -> Option<bool> {
    match value.trim().to_lowercase().as_str() {
        "nam" | "m" | "male" => Some(true),
        "nữ" | "nu" | "f" | "female" => Some(false),
        _ => None,
    }
}

/// Clears an untrusted CCCD number while retaining the useful fields that OCR
/// did decode.  This is intentionally lossy: an empty value is safer than
/// forwarding a plausible-looking but BCA-invalid number.
#[must_use]
pub fn sanitize_cccd_record_for_bca(mut record: ScanRecord) -> ScanRecord {
    if record.document_type == DocumentType::Cccd && !validate_cccd_for_bca(&record) {
        record.document_number.clear();
        let warning = "Số CCCD không khớp quy chuẩn BCA; đã để trống để tránh gửi sai.";
        if record.status_message.trim().is_empty() {
            record.status_message = warning.to_owned();
        } else if !record.status_message.contains(warning) {
            record.status_message = format!("{} • {warning}", record.status_message);
        }
    }
    record
}

/// Attempts to upgrade a generic [`DocumentType::Barcode`] record into a
/// structured CCCD / Passport record (or a [`ScanStatus::Failed`] record if the
/// payload is a corrupted identity QR).
#[must_use]
pub fn recover_record(record: ScanRecord) -> RecoverRecordResult {
    if record.document_type != DocumentType::Barcode || record.is_failed() {
        return RecoverRecordResult {
            record,
            changed: false,
        };
    }

    let raw = if !record.raw_data.trim().is_empty() {
        record.raw_data.as_str()
    } else {
        record.document_number.as_str()
    };

    let parsed = parse_cccd_qr(raw, Some(record.scanned_at));
    match (parsed.status, parsed.record) {
        (CccdQrStatus::Success, Some(rec)) => {
            let mut updated = record;
            updated.document_type = rec.document_type;
            updated.document_number = rec.document_number;
            updated.old_id_number = rec.old_id_number;
            updated.full_name = rec.full_name;
            updated.date_of_birth = rec.date_of_birth;
            updated.gender = rec.gender;
            updated.nationality = rec.nationality;
            updated.issuing_country = rec.issuing_country;
            updated.address = rec.address;
            updated.issue_date = rec.issue_date;
            updated.expiry_date = rec.expiry_date;
            RecoverRecordResult {
                record: updated,
                changed: true,
            }
        }
        (CccdQrStatus::MalformedDocumentQr, Some(rec)) => {
            let mut updated = record;
            updated.document_type = rec.document_type;
            updated.document_number = rec.document_number;
            updated.full_name = rec.full_name;
            updated.date_of_birth.clear();
            updated.gender.clear();
            updated.nationality.clear();
            updated.scan_status = ScanStatus::Failed;
            updated.status_message = parsed.message.unwrap_or(rec.status_message);
            RecoverRecordResult {
                record: updated,
                changed: true,
            }
        }
        _ => RecoverRecordResult {
            record,
            changed: false,
        },
    }
}

/// Parses a raw QR string into a CCCD, VNeID, or Passport [`ScanRecord`].
///
/// Supports:
/// 1. Pipe-delimited Passport QR with prefix (`HC|`, `PP|`, `PASSPORT|`, `HỘ CHIẾU|`)
/// 2. Pipe-delimited CCCD / VNeID QR (7-field standard, 6-field compact, optional prefix)
/// 3. Pipe-delimited Passport QR without prefix
/// 4. Malformed identity pipe QR detection (returned as [`CccdQrStatus::MalformedDocumentQr`])
/// 5. ICAO MRZ encoded inside a QR code (TD3 / TD1, strict or relaxed fallback)
/// 6. JSON identity QR payload
/// 7. VNeID home-screen dynamic QR detection ([`CccdQrStatus::VneidEncryptedQr`])
#[must_use]
pub fn parse_cccd_qr(raw_value: &str, scanned_at: Option<DateTime<Utc>>) -> CccdQrParseResult {
    let cleaned = sanitize_raw(raw_value);
    if cleaned.is_empty() {
        return CccdQrParseResult {
            status: CccdQrStatus::Invalid,
            record: None,
            message: None,
        };
    }

    if cleaned.contains('|') {
        let parts: Vec<String> = cleaned
            .split('|')
            .map(collapse_whitespace)
            .collect();

        if parts.len() >= 4 {
            let first_upper = parts[0].to_uppercase();

            // 1. Passport QR with explicit prefix.
            if is_passport_prefix(&first_upper)
                && parts.len() >= 5
                && let Some(passport_rec) =
                    parse_passport_pipe_parts(&parts[1..], &cleaned, scanned_at)
            {
                return CccdQrParseResult {
                    status: CccdQrStatus::Success,
                    record: Some(passport_rec),
                    message: None,
                };
            }

            // 2. CCCD / VNeID QR with optional prefix.
            let cccd_parts = if is_cccd_prefix(&first_upper) && parts.len() >= 5 {
                &parts[1..]
            } else {
                &parts[..]
            };
            let cccd_digits = digits_only(&cccd_parts[0]);
            if is_cccd12(&cccd_digits)
                && let Some(parsed_rec) =
                    parse_pipe_parts(&cccd_digits, cccd_parts, &cleaned, scanned_at)
            {
                return CccdQrParseResult {
                    status: CccdQrStatus::Success,
                    record: Some(sanitize_cccd_record_for_bca(parsed_rec)),
                    message: None,
                };
            }

            // 3. Passport QR without prefix.
            if looks_like_passport_number(&parts[0])
                && let Some(passport_rec) = parse_passport_pipe_parts(&parts, &cleaned, scanned_at)
            {
                return CccdQrParseResult {
                    status: CccdQrStatus::Success,
                    record: Some(passport_rec),
                    message: None,
                };
            }

            // 4. Detect malformed CCCD / Passport pipe QR.
            if let Some(malformed) = detect_malformed_document_qr(&parts, &cleaned, scanned_at) {
                return malformed;
            }
        }
    }

    // 5. ICAO MRZ encoded inside a QR code.
    if let Some(mrz_qr) = try_parse_mrz_qr(&cleaned, scanned_at) {
        return CccdQrParseResult {
            status: CccdQrStatus::Success,
            record: Some(sanitize_cccd_record_for_bca(mrz_qr)),
            message: None,
        };
    }

    // 6. JSON identity QR.
    if let Some(json_qr) = try_parse_json_identity_qr(&cleaned, scanned_at) {
        return CccdQrParseResult {
            status: CccdQrStatus::Success,
            record: Some(sanitize_cccd_record_for_bca(json_qr)),
            message: None,
        };
    }

    // 7. VNeID dynamic / encrypted QR.
    if is_likely_vneid_dynamic_qr(&cleaned) {
        return CccdQrParseResult {
            status: CccdQrStatus::VneidEncryptedQr,
            record: None,
            message: Some(
                "Đây là mã QR động trang chủ VNeID (đã mã hóa). Hãy mở mục \"Thẻ Căn cước\" trên VNeID để quét trực tiếp!".to_owned(),
            ),
        };
    }

    CccdQrParseResult {
        status: CccdQrStatus::Invalid,
        record: None,
        message: None,
    }
}

/// Detects VNeID home-screen dynamic QR payloads (encrypted/tokenized/vneid links).
#[must_use]
pub fn is_likely_vneid_dynamic_qr(raw: &str) -> bool {
    let lower = raw.to_lowercase();
    if lower.contains("vneid") || lower.contains("dancuquocgia") || lower.contains("bocongan") {
        return true;
    }
    if raw.starts_with("eyJ") && raw.split('.').count() == 3 {
        return true;
    }
    let is_long_token = raw.len() >= 64
        && !raw.contains(' ')
        && !raw.contains('|')
        && !lower.starts_with("http");
    is_long_token
        && raw
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'_' | b'-' | b'.' | b':'))
}

fn sanitize_raw(raw: &str) -> String {
    raw.chars()
        .filter(|&c| !matches!(c, '\u{FEFF}' | '\u{200B}'..='\u{200D}' | '\0'))
        .map(|c| match c {
            '｜' | '¦' => '|',
            other => other,
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

fn collapse_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn digits_only(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

fn is_cccd12(s: &str) -> bool {
    s.len() == 12 && s.bytes().all(|b| b.is_ascii_digit())
}

fn is_digits_8_to_12(s: &str) -> bool {
    (8..=12).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}

fn parse_pipe_parts(
    cccd: &str,
    parts: &[String],
    raw_data: &str,
    scanned_at: Option<DateTime<Utc>>,
) -> Option<ScanRecord> {
    // Variant A (compact without old CMND column):
    // `CCCD|FULL_NAME|DOB|GENDER|ADDRESS[|ISSUE_DATE[|EXPIRY_DATE]]`
    let compact_no_old_id = parts.len() >= 4
        && !parts[1].is_empty()
        && !is_digits_8_to_12(&parts[1])
        && looks_like_person_name(&parts[1])
        && looks_like_date(&parts[2]);

    if compact_no_old_id {
        let full_name = parts[1].clone();
        let dob = format_date_flexible(&parts[2]);
        let gender = normalize_gender(&parts[3]);
        let address = parts.get(4).cloned().unwrap_or_default();
        let issue_date = parts
            .get(5)
            .map(|s| format_date_flexible(s))
            .unwrap_or_default();
        let expiry_date = parts
            .get(6)
            .filter(|s| looks_like_date(s))
            .map(|s| format_date_flexible(s))
            .unwrap_or_default();

        return Some(ScanRecord {
            id: None,
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdQr,
            document_number: cccd.to_owned(),
            old_id_number: String::new(),
            full_name,
            date_of_birth: dob,
            gender,
            nationality: "Việt Nam".to_owned(),
            issuing_country: "VNM".to_owned(),
            address,
            issue_date,
            expiry_date,
            note: String::new(),
            raw_data: raw_data.to_owned(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: scanned_at.unwrap_or_else(Utc::now),
        });
    }

    // Variant B (standard Vietnam CCCD / Thẻ Căn cước 2024):
    // `CCCD|OLD_CMND|FULL_NAME|DOB|GENDER|ADDRESS[|ISSUE_DATE[|EXPIRY_DATE]]`
    if parts.len() >= 5 {
        let old_id = parts[1].clone();
        let full_name = parts[2].clone();
        if !parts[3].is_empty() && !looks_like_date(&parts[3]) {
            return None;
        }
        if full_name.is_empty() {
            return None;
        }
        let dob = format_date_flexible(&parts[3]);
        let gender = normalize_gender(&parts[4]);
        let address = parts.get(5).cloned().unwrap_or_default();
        let issue_date = parts
            .get(6)
            .filter(|s| looks_like_date(s))
            .map(|s| format_date_flexible(s))
            .unwrap_or_default();
        let expiry_date = parts
            .get(7)
            .filter(|s| looks_like_date(s))
            .map(|s| format_date_flexible(s))
            .unwrap_or_default();

        return Some(ScanRecord {
            id: None,
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdQr,
            document_number: cccd.to_owned(),
            old_id_number: old_id,
            full_name,
            date_of_birth: dob,
            gender,
            nationality: "Việt Nam".to_owned(),
            issuing_country: "VNM".to_owned(),
            address,
            issue_date,
            expiry_date,
            note: String::new(),
            raw_data: raw_data.to_owned(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: scanned_at.unwrap_or_else(Utc::now),
        });
    }

    None
}

fn detect_malformed_document_qr(
    parts: &[String],
    raw_data: &str,
    scanned_at: Option<DateTime<Utc>>,
) -> Option<CccdQrParseResult> {
    if parts.len() < 4 || parts.len() > 9 {
        return None;
    }
    let first_upper = parts[0].to_uppercase();
    let has_passport_prefix = is_passport_prefix(&first_upper);
    let has_cccd_prefix = is_cccd_prefix(&first_upper);

    let effective = if has_passport_prefix || has_cccd_prefix {
        &parts[1..]
    } else {
        parts
    };
    if effective.len() < 4 {
        return None;
    }

    let raw_id = effective[0].trim();
    let name_at_1 = looks_like_person_name(&effective[1]);
    let name_at_2 = effective.len() >= 3 && looks_like_person_name(&effective[2]);

    let has_gender_token = effective.iter().any(|p| {
        matches!(
            p.trim().to_lowercase().as_str(),
            "nam" | "nữ" | "nu" | "khác" | "khac" | "male" | "female"
        )
    });
    let has_8_digit_slot = effective.iter().skip(1).any(|p| {
        let t = p.trim();
        t.len() == 8 && t.bytes().all(|b| b.is_ascii_digit())
    });
    let looks_like_attempted_id = (6..=15).contains(&raw_id.len())
        && raw_id.bytes().all(|b| b.is_ascii_alphanumeric())
        && raw_id.bytes().filter(u8::is_ascii_digit).count() >= 4;

    let clearly_identity_qr = has_passport_prefix
        || has_cccd_prefix
        || (effective.len() >= 5
            && looks_like_attempted_id
            && (name_at_1 || name_at_2)
            && (has_gender_token || has_8_digit_slot));

    if !clearly_identity_qr {
        return None;
    }

    let doc_type = if has_passport_prefix {
        DocumentType::Passport
    } else {
        DocumentType::Cccd
    };
    let parsed_name = if name_at_2 {
        effective[2].trim()
    } else if name_at_1 {
        effective[1].trim()
    } else {
        ""
    };
    let dob_candidate = if name_at_2 {
        effective.get(3).map_or("", |s| s.trim())
    } else {
        effective.get(2).map_or("", |s| s.trim())
    };

    let mut issues = Vec::new();
    if doc_type == DocumentType::Cccd && !is_cccd12(raw_id) {
        issues.push(format!("Số CCCD sai định dạng ({raw_id})"));
    } else if doc_type == DocumentType::Passport
        && !((6..=12).contains(&raw_id.len()) && raw_id.bytes().all(|b| b.is_ascii_alphanumeric()))
    {
        issues.push(format!("Số hộ chiếu sai định dạng ({raw_id})"));
    }
    if !dob_candidate.is_empty() && !looks_like_date(dob_candidate) {
        issues.push(format!("Ngày sinh không hợp lệ ({dob_candidate})"));
    }
    if parsed_name.is_empty() {
        issues.push("Thiếu họ tên".to_owned());
    }

    let detail_msg = if issues.is_empty() {
        "Mã QR giấy tờ sai định dạng hoặc bị lỗi dữ liệu.".to_owned()
    } else {
        format!("Mã QR giấy tờ không hợp lệ: {}", issues.join(" • "))
    };

    Some(CccdQrParseResult {
        status: CccdQrStatus::MalformedDocumentQr,
        message: Some(detail_msg.clone()),
        record: Some(ScanRecord {
            id: None,
            document_type: doc_type,
            scan_source: ScanSource::CccdQr,
            document_number: raw_id.to_owned(),
            old_id_number: String::new(),
            full_name: if parsed_name.is_empty() {
                "Mã QR giấy tờ bị lỗi".to_owned()
            } else {
                parsed_name.to_owned()
            },
            date_of_birth: String::new(),
            gender: String::new(),
            nationality: String::new(),
            issuing_country: String::new(),
            address: String::new(),
            issue_date: String::new(),
            expiry_date: String::new(),
            note: String::new(),
            raw_data: raw_data.to_owned(),
            scan_status: ScanStatus::Failed,
            status_message: detail_msg,
            image_path: String::new(),
            scanned_at: scanned_at.unwrap_or_else(Utc::now),
        }),
    })
}

fn is_passport_prefix(upper: &str) -> bool {
    matches!(upper, "HC" | "PP" | "PASSPORT" | "HỘ CHIẾU" | "HO CHIEU")
}

fn is_cccd_prefix(upper: &str) -> bool {
    matches!(upper, "CCCD" | "VNEID" | "CMND" | "ID")
}

fn looks_like_passport_number(value: &str) -> bool {
    let cleaned = value.trim().to_uppercase();
    passport_no_regex().is_some_and(|re| re.is_match(&cleaned))
}

fn parse_passport_pipe_parts(
    parts: &[String],
    raw_data: &str,
    scanned_at: Option<DateTime<Utc>>,
) -> Option<ScanRecord> {
    if parts.len() < 4 {
        return None;
    }
    let passport_number: String = parts[0]
        .to_uppercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !(6..=12).contains(&passport_number.len())
        || !passport_number.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        || !passport_number.bytes().any(|b| b.is_ascii_digit())
    {
        return None;
    }

    let full_name = parts[1].trim();
    if full_name.is_empty() || !looks_like_person_name(full_name) {
        return None;
    }

    let dob_raw = parts[2].trim();
    if !looks_like_date(dob_raw) {
        return None;
    }
    let dob = format_date_flexible(dob_raw);
    let gender = normalize_gender(&parts[3]);

    let nationality_raw = parts.get(4).map_or("", |s| s.trim());
    let mut issuing_country = String::new();
    let mut nationality = String::new();
    if !nationality_raw.is_empty() {
        let upper_nat = nationality_raw.to_uppercase();
        if upper_nat.len() == 3 && upper_nat.bytes().all(|b| b.is_ascii_uppercase()) {
            issuing_country = upper_nat;
        }
        nationality = mrz::country_name(nationality_raw);
    }

    let mut expiry_date = String::new();
    let mut issue_date = String::new();
    let mut old_id_number = String::new();
    for token in parts.iter().skip(5) {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        if looks_like_date(token) {
            let formatted = format_date_flexible(token);
            if expiry_date.is_empty() {
                expiry_date = formatted;
            } else if issue_date.is_empty() {
                issue_date = formatted;
            }
        } else if old_id_number.is_empty() && is_digits_8_to_12(token) {
            old_id_number = token.to_owned();
        }
    }

    Some(ScanRecord {
        id: None,
        document_type: DocumentType::Passport,
        scan_source: ScanSource::CccdQr,
        document_number: passport_number,
        old_id_number,
        full_name: full_name.to_owned(),
        date_of_birth: dob,
        gender,
        nationality,
        issuing_country,
        address: String::new(),
        issue_date,
        expiry_date,
        note: String::new(),
        raw_data: raw_data.to_owned(),
        scan_status: ScanStatus::Success,
        status_message: String::new(),
        image_path: String::new(),
        scanned_at: scanned_at.unwrap_or_else(Utc::now),
    })
}

fn try_parse_mrz_qr(raw: &str, scanned_at: Option<DateTime<Utc>>) -> Option<ScanRecord> {
    if !raw.contains("<<") {
        return None;
    }

    if let Some(mut strict) = mrz::parse_from_ocr_text(raw, true, true, scanned_at) {
        strict.scan_source = ScanSource::CccdQr;
        strict.raw_data = raw.to_owned();
        return Some(strict);
    }

    let mut lines: Vec<String> = raw
        .lines()
        .map(|l| l.trim().replace(' ', "").to_uppercase())
        .filter(|l| !l.is_empty())
        .collect();

    // Single-line concatenated TD3 MRZ (80..=92 ASCII chars).
    if lines.len() == 1
        && lines[0].is_ascii()
        && (80..=92).contains(&lines[0].len())
        && lines[0].starts_with('P')
    {
        let single = lines[0].clone();
        lines = vec![single[0..44].to_owned(), single[44..].to_owned()];
    }

    let now = scanned_at.unwrap_or_else(Utc::now);

    // TD3 Passport MRZ fallback (2 lines x 44 chars).
    if lines.len() >= 2
        && lines[0].is_ascii()
        && lines[1].is_ascii()
        && lines[0].starts_with('P')
        && lines[0].len() >= 20
        && lines[1].len() >= 28
    {
        let l1 = &lines[0];
        let l2 = pad_right_angle(&lines[1], 44);
        let issuing_country = l1[2..5].replace('<', "");
        let full_name = parse_simple_mrz_name(&l1[5..]);
        let doc_number = l2[0..9].replace('<', "");
        let nat_code = l2[10..13].replace('<', "");
        let dob = format_mrz_yymmdd(&l2[13..19], false, now.year());
        let sex_char = l2.as_bytes()[20] as char;
        let expiry = format_mrz_yymmdd(&l2[21..27], true, now.year());
        let personal_id = l2[28..42].replace('<', "");

        if doc_number.len() >= 5 && !full_name.is_empty() && !dob.is_empty() {
            let gender = match sex_char {
                'M' => "Nam",
                'F' => "Nữ",
                _ => "",
            };
            let resolved_nat = if !nat_code.is_empty() {
                mrz::country_name(&nat_code)
            } else {
                mrz::country_name(&issuing_country)
            };
            return Some(ScanRecord {
                id: None,
                document_type: DocumentType::Passport,
                scan_source: ScanSource::CccdQr,
                document_number: doc_number,
                old_id_number: personal_id,
                full_name,
                date_of_birth: dob,
                gender: gender.to_owned(),
                nationality: resolved_nat,
                issuing_country,
                address: String::new(),
                issue_date: String::new(),
                expiry_date: expiry,
                note: String::new(),
                raw_data: raw.to_owned(),
                scan_status: ScanStatus::Success,
                status_message: String::new(),
                image_path: String::new(),
                scanned_at: now,
            });
        }
    }

    // TD1 ID Card / CCCD MRZ fallback (3 lines x 30 chars).
    if lines.len() >= 3
        && lines[0].is_ascii()
        && lines[1].is_ascii()
        && (lines[0].starts_with('I') || lines[0].starts_with('A') || lines[0].starts_with('C'))
        && lines[0].len() >= 15
        && lines[1].len() >= 18
        && lines[2].contains("<<")
    {
        let l1 = pad_right_angle(&lines[0], 30);
        let l2 = pad_right_angle(&lines[1], 30);
        let l3 = &lines[2];

        let issuing_country = l1[2..5].replace('<', "");
        let doc9 = l1[5..14].replace('<', "");
        let opt1 = l1[15..30].replace('<', "");
        let cccd12 = find_12_digits(&opt1);
        let doc_number = if issuing_country == "VNM" {
            cccd12.unwrap_or(doc9)
        } else {
            doc9
        };

        let dob = format_mrz_yymmdd(&l2[0..6], false, now.year());
        let sex_char = l2.as_bytes()[7] as char;
        let expiry = format_mrz_yymmdd(&l2[8..14], true, now.year());
        let nat_code = l2[15..18].replace('<', "");
        let full_name = parse_simple_mrz_name(l3);

        if doc_number.len() >= 6 && !full_name.is_empty() && !dob.is_empty() {
            let gender = match sex_char {
                'M' => "Nam",
                'F' => "Nữ",
                _ => "",
            };
            let resolved_nat = if !nat_code.is_empty() {
                mrz::country_name(&nat_code)
            } else {
                mrz::country_name(&issuing_country)
            };
            return Some(ScanRecord {
                id: None,
                document_type: DocumentType::Cccd,
                scan_source: ScanSource::CccdQr,
                document_number: doc_number,
                old_id_number: String::new(),
                full_name,
                date_of_birth: dob,
                gender: gender.to_owned(),
                nationality: resolved_nat,
                issuing_country,
                address: String::new(),
                issue_date: String::new(),
                expiry_date: expiry,
                note: String::new(),
                raw_data: raw.to_owned(),
                scan_status: ScanStatus::Success,
                status_message: String::new(),
                image_path: String::new(),
                scanned_at: now,
            });
        }
    }

    None
}

fn pad_right_angle(s: &str, target: usize) -> String {
    if s.len() >= target {
        return s.to_owned();
    }
    format!("{s}{}", "<".repeat(target - s.len()))
}

fn find_12_digits(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    if bytes.len() < 12 {
        return None;
    }
    for window in bytes.windows(12) {
        if window.iter().all(u8::is_ascii_digit) {
            return String::from_utf8(window.to_vec()).ok();
        }
    }
    None
}

fn parse_simple_mrz_name(raw_name_section: &str) -> String {
    let trimmed = raw_name_section.trim_end_matches('<');
    if trimmed.is_empty() {
        return String::new();
    }
    let mut parts = Vec::new();
    for seg in trimmed.split("<<") {
        for word in seg.split('<') {
            let w = word.trim();
            if !w.is_empty() {
                parts.push(w);
            }
        }
    }
    parts.join(" ")
}

fn format_mrz_yymmdd(yymmdd: &str, is_expiry: bool, current_year: i32) -> String {
    if yymmdd.len() != 6 || !yymmdd.bytes().all(|b| b.is_ascii_digit()) {
        return String::new();
    }
    let yy = yymmdd[0..2].parse::<i32>().unwrap_or(0);
    let mm = yymmdd[2..4].parse::<u32>().unwrap_or(0);
    let dd = yymmdd[4..6].parse::<u32>().unwrap_or(0);
    if !(1..=12).contains(&mm) || !(1..=31).contains(&dd) {
        return String::new();
    }
    let current_yy = current_year % 100;
    let yyyy = if is_expiry {
        if yy <= current_yy + 25 {
            2000 + yy
        } else {
            1900 + yy
        }
    } else if yy <= current_yy {
        2000 + yy
    } else {
        1900 + yy
    };
    format!("{dd:02}/{mm:02}/{yyyy}")
}

fn try_parse_json_identity_qr(raw: &str, scanned_at: Option<DateTime<Utc>>) -> Option<ScanRecord> {
    if !raw.starts_with('{') || !raw.ends_with('}') {
        return None;
    }
    let decoded: Value = serde_json::from_str(raw).ok()?;
    let map = decoded.as_object()?;

    let mut normalized = HashMap::new();
    for (key, value) in map {
        let k: String = key
            .trim()
            .to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-' | '.'))
            .collect();
        let v = match value {
            Value::Null => String::new(),
            Value::String(s) => s.trim().to_owned(),
            other => other.to_string().trim().to_owned(),
        };
        if !k.is_empty() && !v.is_empty() {
            normalized.insert(k, v);
        }
    }

    let pick = |keys: &[&str]| -> String {
        for key in keys {
            if let Some(v) = normalized.get(*key)
                && !v.is_empty()
            {
                return v.clone();
            }
        }
        String::new()
    };

    let full_name = pick(&[
        "fullname",
        "name",
        "hoten",
        "hovaten",
        "displayname",
        "tenkhach",
        "guestname",
    ]);
    let passport_val = pick(&["passport", "passportnumber", "sohochieu", "hc"]);
    let cccd_val = pick(&[
        "cccd",
        "socccd",
        "cmnd",
        "idnumber",
        "identitynumber",
        "documentnumber",
        "sogiayto",
    ]);
    let doc_number = if !passport_val.is_empty() {
        passport_val.clone()
    } else {
        cccd_val
    };
    if full_name.is_empty() || doc_number.is_empty() {
        return None;
    }

    let type_hint = pick(&["type", "documenttype", "loai"]).to_lowercase();
    let is_passport = !passport_val.is_empty()
        || type_hint.contains("passport")
        || type_hint.contains("hochieu")
        || type_hint.contains("hộ chiếu")
        || type_hint == "hc"
        || looks_like_passport_number(&doc_number);

    let dob = format_date_flexible(&pick(&["dob", "dateofbirth", "ngaysinh", "birthday"]));
    let gender = normalize_gender(&pick(&["gender", "sex", "gioitinh"]));
    let nat_raw = pick(&["nationality", "quoctich", "country"]);
    let nationality = if !nat_raw.is_empty() {
        mrz::country_name(&nat_raw)
    } else if is_passport {
        String::new()
    } else {
        "Việt Nam".to_owned()
    };

    Some(ScanRecord {
        id: None,
        document_type: if is_passport {
            DocumentType::Passport
        } else {
            DocumentType::Cccd
        },
        scan_source: ScanSource::CccdQr,
        document_number: doc_number.to_uppercase(),
        old_id_number: String::new(),
        full_name,
        date_of_birth: dob,
        gender,
        nationality,
        issuing_country: String::new(),
        address: pick(&["address", "diachi", "noithuongtru"]),
        issue_date: format_date_flexible(&pick(&["issuedate", "ngaycap"])),
        expiry_date: format_date_flexible(&pick(&["expirydate", "ngayhethan"])),
        note: String::new(),
        raw_data: raw.to_owned(),
        scan_status: ScanStatus::Success,
        status_message: String::new(),
        image_path: String::new(),
        scanned_at: scanned_at.unwrap_or_else(Utc::now),
    })
}

fn looks_like_person_name(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.chars().count() < 3 || trimmed.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    trimmed.contains(' ')
}

fn looks_like_date(value: &str) -> bool {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return false;
    }
    if ymd_sep_regex().is_some_and(|re| re.is_match(trimmed))
        || dmy_sep_regex().is_some_and(|re| re.is_match(trimmed))
    {
        return true;
    }
    let digits = digits_only(trimmed);
    if digits.len() != 8 {
        return false;
    }
    let dd = digits[0..2].parse::<u32>().unwrap_or(0);
    let mm = digits[2..4].parse::<u32>().unwrap_or(0);
    let yyyy = digits[4..8].parse::<u32>().unwrap_or(0);
    if (1..=31).contains(&dd) && (1..=12).contains(&mm) && (1900..=2100).contains(&yyyy) {
        return true;
    }
    let y4 = digits[0..4].parse::<u32>().unwrap_or(0);
    let m2 = digits[4..6].parse::<u32>().unwrap_or(0);
    let d2 = digits[6..8].parse::<u32>().unwrap_or(0);
    (1900..=2100).contains(&y4) && (1..=12).contains(&m2) && (1..=31).contains(&d2)
}

fn format_date_flexible(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    if let Some(re) = ymd_sep_regex()
        && let Some(caps) = re.captures(trimmed)
        && let (Some(y), Some(m), Some(d)) = (caps.get(1), caps.get(2), caps.get(3))
    {
        return format!("{:0>2}/{:0>2}/{}", d.as_str(), m.as_str(), y.as_str());
    }

    if let Some(re) = dmy_sep_regex()
        && let Some(caps) = re.captures(trimmed)
        && let (Some(d), Some(m), Some(y)) = (caps.get(1), caps.get(2), caps.get(3))
    {
        return format!("{:0>2}/{:0>2}/{}", d.as_str(), m.as_str(), y.as_str());
    }

    let digits = digits_only(trimmed);
    if digits.len() != 8 {
        return trimmed.to_owned();
    }

    let first4 = digits[0..4].parse::<u32>().unwrap_or(0);
    let first2 = digits[0..2].parse::<u32>().unwrap_or(0);
    let mid2 = digits[2..4].parse::<u32>().unwrap_or(0);
    let last4 = digits[4..8].parse::<u32>().unwrap_or(0);

    if (1..=31).contains(&first2) && (1..=12).contains(&mid2) && (1900..=2100).contains(&last4) {
        return format!("{}/{}/{}", &digits[0..2], &digits[2..4], &digits[4..8]);
    }

    if (1900..=2100).contains(&first4) {
        return format!("{}/{}/{}", &digits[6..8], &digits[4..6], first4);
    }

    trimmed.to_owned()
}

fn normalize_gender(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "nam" | "m" | "male" => "Nam".to_owned(),
        "nữ" | "nu" | "f" | "female" => "Nữ".to_owned(),
        _ => raw.trim().to_owned(),
    }
}

fn passport_no_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Z]{1,2}\d{6,9}$").ok())
        .as_ref()
}

fn ymd_sep_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{4})[/\-.](\d{1,2})[/\-.](\d{1,2})$").ok())
        .as_ref()
}

fn dmy_sep_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\d{1,2})[/\-.](\d{1,2})[/\-.](\d{4})$").ok())
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_standard_7_field_vietnam_cccd_qr() {
        let raw = "\u{FEFF}079095001234|212345678|Nguyễn Văn An|15051995|Nam|123 Nguyễn Huệ, Q1, TP.HCM|10012022";
        let res = parse_cccd_qr(raw, None);
        assert_eq!(res.status, CccdQrStatus::Success);
        assert!(res.record.is_some());
        if let Some(rec) = res.record {
            assert_eq!(rec.document_type, DocumentType::Cccd);
            assert_eq!(rec.document_number, "079095001234");
            assert_eq!(rec.old_id_number, "212345678");
            assert_eq!(rec.full_name, "Nguyễn Văn An");
            assert_eq!(rec.date_of_birth, "15/05/1995");
            assert_eq!(rec.gender, "Nam");
            assert_eq!(rec.address, "123 Nguyễn Huệ, Q1, TP.HCM");
            assert_eq!(rec.issue_date, "10/01/2022");
            assert_eq!(rec.nationality, "Việt Nam");
        }
    }

    #[test]
    fn parses_compact_6_field_cccd_without_old_cmnd() {
        let raw = "048198004411|Trần Thị Mai|14091998|Nữ|Đà Nẵng|01052023";
        let res = parse_cccd_qr(raw, None);
        assert_eq!(res.status, CccdQrStatus::Success);
        if let Some(rec) = res.record {
            assert_eq!(rec.document_number, "048198004411");
            assert_eq!(rec.old_id_number, "");
            assert_eq!(rec.full_name, "Trần Thị Mai");
            assert_eq!(rec.date_of_birth, "14/09/1998");
            assert_eq!(rec.gender, "Nữ");
            assert_eq!(rec.issue_date, "01/05/2023");
        }
    }

    #[test]
    fn parses_passport_pipe_qr_with_prefix() {
        let raw = "HC|P01234567|PHẠM THỊ LAN|14091988|Nữ|VNM|14092033|048188009876";
        let res = parse_cccd_qr(raw, None);
        assert_eq!(res.status, CccdQrStatus::Success);
        if let Some(rec) = res.record {
            assert_eq!(rec.document_type, DocumentType::Passport);
            assert_eq!(rec.document_number, "P01234567");
            assert_eq!(rec.full_name, "PHẠM THỊ LAN");
            assert_eq!(rec.date_of_birth, "14/09/1988");
            assert_eq!(rec.expiry_date, "14/09/2033");
            assert_eq!(rec.old_id_number, "048188009876");
            assert_eq!(rec.issuing_country, "VNM");
            assert_eq!(rec.nationality, "Việt Nam");
        }
    }

    #[test]
    fn detects_malformed_document_qr() {
        let raw = "079095ABC||Ngô Bảo Châu|99992099|Khác|Hà Nội|00000000";
        let res = parse_cccd_qr(raw, None);
        assert_eq!(res.status, CccdQrStatus::MalformedDocumentQr);
        assert!(res.message.as_deref().is_some_and(|m| m.contains("Số CCCD sai định dạng")));
        assert!(res.record.is_some_and(|r| r.is_failed()));
    }

    #[test]
    fn detects_vneid_dynamic_qr() {
        let jwt = "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.eyJzdWIiOiIxMjM0NTYifQ.signature_part_here";
        let res = parse_cccd_qr(jwt, None);
        assert_eq!(res.status, CccdQrStatus::VneidEncryptedQr);
        assert!(res.message.is_some());
    }

    #[test]
    fn parses_json_identity_qr() {
        let raw = r#"{"hoTen":"Lê Minh Quân","cccd":"001090001122","ngaySinh":"1990-08-20","gioiTinh":"Nam"}"#;
        let res = parse_cccd_qr(raw, None);
        assert_eq!(res.status, CccdQrStatus::Success);
        if let Some(rec) = res.record {
            assert_eq!(rec.document_type, DocumentType::Cccd);
            assert_eq!(rec.document_number, "001090001122");
            assert_eq!(rec.full_name, "Lê Minh Quân");
            assert_eq!(rec.date_of_birth, "20/08/1990");
        }
    }

    #[test]
    fn recovers_generic_barcode_record_into_cccd() {
        let barcode_rec = ScanRecord {
            id: Some(7),
            document_type: DocumentType::Barcode,
            scan_source: ScanSource::Barcode,
            document_number: "079095001234||Nguyễn Văn An|15051995|Nam|TP.HCM|10012022".to_owned(),
            old_id_number: String::new(),
            full_name: "QR Code".to_owned(),
            date_of_birth: String::new(),
            gender: String::new(),
            nationality: String::new(),
            issuing_country: String::new(),
            address: String::new(),
            issue_date: String::new(),
            expiry_date: String::new(),
            note: String::new(),
            raw_data: "079095001234||Nguyễn Văn An|15051995|Nam|TP.HCM|10012022".to_owned(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: Utc::now(),
        };
        let recovered = recover_record(barcode_rec);
        assert!(recovered.changed);
        assert_eq!(recovered.record.document_type, DocumentType::Cccd);
        assert_eq!(recovered.record.document_number, "079095001234");
        assert_eq!(recovered.record.full_name, "Nguyễn Văn An");
    }
}
