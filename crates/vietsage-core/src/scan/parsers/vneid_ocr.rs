//! Fallback OCR parser for VNeID electronic CCCD card images and physical CCCD
//! front sides when the QR code is blurred, glared, or cropped out.

use std::sync::OnceLock;

use chrono::{DateTime, NaiveDate, Utc};
use regex::Regex;

use crate::scan::model::{DocumentType, ScanRecord, ScanSource, ScanStatus};
use super::cccd_qr::sanitize_cccd_record_for_bca;

/// Extracts a CCCD [`ScanRecord`] from raw OCR text of a VNeID / physical CCCD front card.
#[must_use]
pub fn parse_from_ocr_text(
    ocr_text: &str,
    scanned_at: Option<DateTime<Utc>>,
) -> Option<ScanRecord> {
    let raw_lines: Vec<&str> = ocr_text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    if raw_lines.len() < 3 {
        return None;
    }

    // 1. Must contain a valid 12-digit Vietnam CCCD number (starts with 0).
    let cccd_number = cccd12_regex()?
        .captures(ocr_text)?
        .get(1)?
        .as_str()
        .to_owned();

    // 2. Extract Full Name.
    let full_name = extract_full_name(&raw_lines);
    if full_name.is_empty() {
        return None;
    }

    // 3. Extract Dates (earliest = DOB, latest if >= 2 = expiry date).
    let dates = extract_dates(ocr_text);
    let dob = dates.first()?.clone();
    let expiry_date = if dates.len() >= 2 {
        dates.last().cloned().unwrap_or_default()
    } else {
        String::new()
    };

    // 4. Extract Gender.
    let gender = extract_gender(ocr_text);

    // 5. Extract Address.
    let address = extract_address(&raw_lines);

    Some(sanitize_cccd_record_for_bca(ScanRecord {
        id: None,
        document_type: DocumentType::Cccd,
        scan_source: ScanSource::VneidOcr,
        document_number: cccd_number,
        old_id_number: String::new(),
        full_name,
        date_of_birth: dob,
        gender,
        nationality: "Việt Nam".to_owned(),
        issuing_country: "VNM".to_owned(),
        address,
        issue_date: String::new(),
        expiry_date,
        note: String::new(),
        raw_data: ocr_text.trim().to_owned(),
        scan_status: ScanStatus::Success,
        status_message: String::new(),
        image_path: String::new(),
        scanned_at: scanned_at.unwrap_or_else(Utc::now),
    }))
}

fn extract_full_name(lines: &[&str]) -> String {
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_lowercase();
        if lower.contains("họ và tên")
            || lower.contains("ho va ten")
            || lower.contains("full name")
            || lower.contains("họ, chữ đệm và tên")
        {
            if let Some(colon_idx) = line.find(':') {
                let after = line[(colon_idx + 1)..].trim();
                if looks_like_name(after) {
                    return after.to_owned();
                }
            }
            if let Some(next_line) = lines.get(i + 1) {
                let candidate = next_line.trim();
                if looks_like_name(candidate) {
                    return candidate.to_owned();
                }
            }
        }
    }
    String::new()
}

fn looks_like_name(text: &str) -> bool {
    let cleaned = text.trim();
    let char_count = cleaned.chars().count();
    if !(5..=50).contains(&char_count) {
        return false;
    }
    if cleaned.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    if cleaned.split_whitespace().count() < 2 {
        return false;
    }
    let lower = cleaned.to_lowercase();
    const BLOCKED: &[&str] = &[
        "cộng hòa",
        "xã hội",
        "việt nam",
        "độc lập",
        "căn cước",
        "citizen",
        "identity",
        "socialist",
        "republic",
        "date of birth",
        "nationality",
        "place of",
    ];
    !BLOCKED.iter().any(|b| lower.contains(b))
}

fn extract_dates(text: &str) -> Vec<String> {
    let Some(re) = date_regex() else {
        return Vec::new();
    };
    let mut parsed: Vec<(NaiveDate, String)> = Vec::new();
    for caps in re.captures_iter(text) {
        let dd = caps
            .get(1)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        let mm = caps
            .get(2)
            .and_then(|m| m.as_str().parse::<u32>().ok())
            .unwrap_or(0);
        let yyyy = caps
            .get(3)
            .and_then(|m| m.as_str().parse::<i32>().ok())
            .unwrap_or(0);
        if (1..=31).contains(&dd)
            && (1..=12).contains(&mm)
            && (1900..=2100).contains(&yyyy)
            && let Some(date) = NaiveDate::from_ymd_opt(yyyy, mm, dd)
        {
            parsed.push((date, format!("{dd:02}/{mm:02}/{yyyy}")));
        }
    }
    parsed.sort_by_key(|(date, _)| *date);
    let mut unique = Vec::new();
    for (_, formatted) in parsed {
        if !unique.contains(&formatted) {
            unique.push(formatted);
        }
    }
    unique
}

fn extract_gender(text: &str) -> String {
    let Some(re) = gender_regex() else {
        return String::new();
    };
    let Some(caps) = re.captures(text) else {
        return String::new();
    };
    let raw = caps.get(1).map_or("", |m| m.as_str()).to_lowercase();
    match raw.as_str() {
        "nam" | "male" => "Nam".to_owned(),
        "nữ" | "nu" | "female" => "Nữ".to_owned(),
        _ => String::new(),
    }
}

fn extract_address(lines: &[&str]) -> String {
    for (i, line) in lines.iter().enumerate() {
        let lower = line.to_lowercase();
        if lower.contains("nơi thường trú")
            || lower.contains("noi thuong tru")
            || lower.contains("place of residence")
        {
            let mut collected = Vec::new();
            if let Some(colon_idx) = line.find(':') {
                let after = line[(colon_idx + 1)..].trim();
                if after.chars().count() > 3 {
                    collected.push(after);
                }
            }
            for next_line in lines.iter().skip(i + 1).take(2) {
                let next_lower = next_line.to_lowercase();
                if next_lower.contains("có giá trị")
                    || next_lower.contains("date of expiry")
                    || next_lower.contains("ngày cấp")
                {
                    break;
                }
                collected.push(next_line.trim());
            }
            return collected
                .join(", ")
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
        }
    }
    String::new()
}

fn cccd12_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(0\d{11})\b").ok())
        .as_ref()
}

fn date_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b([0-3]\d)[/.\-]([0-1]\d)[/.\-]((?:19|20)\d{2})\b").ok())
        .as_ref()
}

fn gender_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:Giới tính|Gioi tinh|Sex)[^a-zA-ZÀ-ỹ]*(Nam|Nữ|Nu|Male|Female)").ok()
    })
    .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_vneid_front_card_ocr() {
        let text = "\
CỘNG HÒA XÃ HỘI CHỦ NGHĨA VIỆT NAM
CĂN CƯỚC CÔNG DÂN
Số / No.: 079095001234
Họ và tên / Full name:
NGUYỄN VĂN AN
Ngày sinh / Date of birth: 15/05/1995
Giới tính / Sex: Nam
Quốc tịch / Nationality: Việt Nam
Nơi thường trú / Place of residence:
123 Nguyễn Huệ, Quận 1
TP. Hồ Chí Minh
Có giá trị đến / Date of expiry: 15/05/2035";

        let rec = parse_from_ocr_text(text, None);
        assert!(rec.is_some());
        if let Some(rec) = rec {
            assert_eq!(rec.document_type, DocumentType::Cccd);
            assert_eq!(rec.scan_source, ScanSource::VneidOcr);
            assert_eq!(rec.document_number, "079095001234");
            assert_eq!(rec.full_name, "NGUYỄN VĂN AN");
            assert_eq!(rec.date_of_birth, "15/05/1995");
            assert_eq!(rec.expiry_date, "15/05/2035");
            assert_eq!(rec.gender, "Nam");
            assert_eq!(rec.address, "123 Nguyễn Huệ, Quận 1, TP. Hồ Chí Minh");
        }
    }

    #[test]
    fn returns_none_when_cccd_missing() {
        let text = "Họ và tên: NGUYỄN VĂN AN\nNgày sinh: 15/05/1995\nGiới tính: Nam";
        assert!(parse_from_ocr_text(text, None).is_none());
    }
}
