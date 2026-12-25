//! ICAO 9303 MRZ parser with strict check-digit validation and OCR error repair.
//!
//! Supports:
//! - TD3: Passports worldwide (2 lines x 44 chars)
//! - TD1: Vietnam CCCD / ID Card back side (3 lines x 30 chars)

use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Utc};
use regex::Regex;

use crate::scan::model::{DocumentType, ScanRecord, ScanSource, ScanStatus};

/// Lookup table mapping ISO 3166-1 alpha-3 codes to Vietnamese country names.
const COUNTRY_NAMES: &[(&str, &str)] = &[
    ("VNM", "Việt Nam"),
    ("USA", "Hoa Kỳ"),
    ("GBR", "Anh"),
    ("FRA", "Pháp"),
    ("DEU", "Đức"),
    ("JPN", "Nhật Bản"),
    ("KOR", "Hàn Quốc"),
    ("CHN", "Trung Quốc"),
    ("TWN", "Đài Loan"),
    ("HKG", "Hồng Kông"),
    ("SGP", "Singapore"),
    ("THA", "Thái Lan"),
    ("MYS", "Malaysia"),
    ("IDN", "Indonesia"),
    ("PHL", "Philippines"),
    ("KHM", "Campuchia"),
    ("LAO", "Lào"),
    ("MMR", "Myanmar"),
    ("AUS", "Úc"),
    ("NZL", "New Zealand"),
    ("CAN", "Canada"),
    ("IND", "Ấn Độ"),
    ("RUS", "Nga"),
    ("ITA", "Ý"),
    ("ESP", "Tây Ban Nha"),
    ("NLD", "Hà Lan"),
    ("CHE", "Thụy Sĩ"),
    ("SWE", "Thụy Điển"),
    ("NOR", "Na Uy"),
    ("DNK", "Đan Mạch"),
    ("POL", "Ba Lan"),
    ("CZE", "Séc"),
    ("BEL", "Bỉ"),
    ("AUT", "Áo"),
    ("BRA", "Brazil"),
    ("MEX", "Mexico"),
    ("ZAF", "Nam Phi"),
    ("ARE", "UAE"),
    ("SAU", "Ả Rập Xê Út"),
    ("ISR", "Israel"),
    ("TUR", "Thổ Nhĩ Kỳ"),
    ("D<<", "Đức"),
];

fn lookup_country(code: &str) -> Option<&'static str> {
    COUNTRY_NAMES
        .iter()
        .find_map(|(k, v)| (*k == code).then_some(*v))
}

/// Resolves an ISO 3166-1 alpha-3 code (or pre-formatted country name) into a
/// Vietnamese display name.
#[must_use]
pub fn country_name(code_or_name: &str) -> String {
    let trimmed = code_or_name.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let upper = trimmed.to_uppercase();
    lookup_country(&upper)
        .map(str::to_owned)
        .unwrap_or_else(|| trimmed.to_owned())
}

/// Scans an OCR text block and attempts to extract either a TD3 Passport MRZ
/// or a TD1 CCCD / ID card MRZ.
#[must_use]
pub fn parse_from_ocr_text(
    ocr_text: &str,
    allow_passport: bool,
    allow_id_card: bool,
    scanned_at: Option<DateTime<Utc>>,
) -> Option<ScanRecord> {
    let sanitized_lines: Vec<String> = ocr_text
        .lines()
        .map(sanitize_mrz_line)
        .filter(|line| line.len() >= 6)
        .collect();

    let raw_lines: Vec<String> = sanitized_lines
        .iter()
        .filter(|line| line.len() >= 12 && (line.contains('<') || looks_like_mrz_data_line(line)))
        .cloned()
        .collect();

    if allow_passport
        && raw_lines.len() >= 2
        && let Some(td3) = try_parse_td3(&raw_lines, scanned_at)
    {
        return Some(td3);
    }

    // Fallback: if OCR split a tilted MRZ line into two consecutive fragments,
    // stitch adjacent fragments and retry TD3 parsing.
    if allow_passport && sanitized_lines.len() >= 3 {
        let merged_lines = build_merged_fragment_lines(&sanitized_lines);
        if merged_lines.len() >= 2
            && let Some(td3) = try_parse_td3(&merged_lines, scanned_at)
        {
            return Some(td3);
        }
    }

    if allow_id_card
        && raw_lines.len() >= 3
        && let Some(td1) = try_parse_td1(&raw_lines, scanned_at)
    {
        return Some(td1);
    }

    None
}

/// Computes the ICAO 9303 weighted check digit (weights `7, 3, 1` mod 10).
/// Returns `None` if `input` contains an invalid MRZ character.
#[must_use]
pub fn compute_check_digit(input: &str) -> Option<u8> {
    const WEIGHTS: [u32; 3] = [7, 3, 1];
    let mut sum: u32 = 0;
    for (idx, b) in input.bytes().enumerate() {
        let value = char_value(b)?;
        sum += u32::from(value) * WEIGHTS[idx % 3];
    }
    Some((sum % 10) as u8)
}

/// Verifies an ICAO 9303 check digit against `expected_digit` (a single ASCII digit).
#[must_use]
pub fn verify_check_digit(input: &str, expected_digit: char) -> bool {
    let Some(expected) = expected_digit.to_digit(10) else {
        return false;
    };
    compute_check_digit(input).is_some_and(|actual| u32::from(actual) == expected)
}

const fn char_value(b: u8) -> Option<u8> {
    match b {
        b'<' => Some(0),
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'Z' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn looks_like_mrz_data_line(line: &str) -> bool {
    if line.len() < 24 || line.len() > 52 {
        return false;
    }
    line.bytes().filter(u8::is_ascii_digit).count() >= 10
}

fn build_merged_fragment_lines(lines: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for i in 0..lines.len() {
        let current = &lines[i];
        if current.len() >= 12 && (current.contains('<') || looks_like_mrz_data_line(current)) {
            result.push(current.clone());
        }
        if let Some(next) = lines.get(i + 1) {
            let combined = format!("{current}{next}");
            if combined.len() >= 36
                && combined.len() <= 50
                && (combined.contains("<<") || looks_like_mrz_data_line(&combined))
            {
                result.push(combined);
            }
        }
    }
    result
}

fn try_parse_td3(lines: &[String], scanned_at: Option<DateTime<Utc>>) -> Option<ScanRecord> {
    for i in 0..lines.len().saturating_sub(1) {
        let Some(l1_raw) = fit_name_line(&lines[i], 44, Some('P')) else {
            continue;
        };
        if !l1_raw.starts_with('P') {
            continue;
        }
        let max_lookahead = (i + 3).min(lines.len() - 1);
        for line2 in &lines[(i + 1)..=max_lookahead] {
            for l2_raw in fit_data_line_candidates(line2, 44) {
                if let Some(parsed) = parse_td3_pair(&l1_raw, &l2_raw, scanned_at) {
                    return Some(parsed);
                }
            }
        }
    }
    None
}

fn parse_td3_pair(
    l1_raw: &str,
    l2_raw: &str,
    scanned_at: Option<DateTime<Utc>>,
) -> Option<ScanRecord> {
    if l1_raw.len() < 44 || l2_raw.len() < 44 {
        return None;
    }
    let l2_bytes = l2_raw.as_bytes();
    let doc_number_raw = &l2_raw[0..9];
    let doc_check = fix_digit(l2_bytes[9] as char);
    let nationality_raw = fix_alpha(&l2_raw[10..13]);
    let dob_raw = fix_digits(&l2_raw[13..19]);
    let dob_check = fix_digit(l2_bytes[19] as char);
    let sex_char = l2_bytes[20] as char;
    let expiry_raw = fix_digits(&l2_raw[21..27]);
    let expiry_check = fix_digit(l2_bytes[27] as char);
    let optional_raw = &l2_raw[28..42];
    let raw_opt_check = l2_bytes[42] as char;
    let optional_check = if raw_opt_check == '<' {
        '<'
    } else {
        fix_digit(raw_opt_check)
    };
    let composite_check = fix_digit(l2_bytes[43] as char);

    if !is_valid_date6(&dob_raw) || !is_valid_date6(&expiry_raw) {
        return None;
    }
    if !verify_check_digit(&dob_raw, dob_check) {
        return None;
    }
    if !verify_check_digit(&expiry_raw, expiry_check) {
        return None;
    }

    let valid_doc_number = if verify_check_digit(doc_number_raw, doc_check) {
        doc_number_raw.to_owned()
    } else {
        try_fix_passport_number(doc_number_raw, doc_check)?
    };

    let prefix_for_composite =
        format!("{valid_doc_number}{doc_check}{dob_raw}{dob_check}{expiry_raw}{expiry_check}");
    let valid_optional = resolve_valid_optional(
        optional_raw,
        optional_check,
        &prefix_for_composite,
        composite_check,
    )?;

    let clean_doc_no = valid_doc_number.replace('<', "").trim().to_owned();
    if clean_doc_no.len() < 5 {
        return None;
    }

    let clean_optional = valid_optional.replace('<', "").trim().to_owned();
    let nationality_code = nationality_raw.replace('<', "");
    let (issuing_code, name_field) = extract_td3_header_and_name(l1_raw, &nationality_code);
    let full_name = parse_mrz_name(name_field, &issuing_code, &nationality_code);
    if full_name.is_empty() {
        return None;
    }

    let now = scanned_at.unwrap_or_else(Utc::now);
    let resolved_issuing = if issuing_code.is_empty() {
        nationality_code.clone()
    } else {
        issuing_code
    };

    Some(ScanRecord {
        id: None,
        document_type: DocumentType::Passport,
        scan_source: ScanSource::PassportMrz,
        document_number: clean_doc_no,
        old_id_number: clean_optional,
        full_name,
        date_of_birth: format_mrz_dob(&dob_raw, now.year()),
        gender: parse_mrz_sex(sex_char).to_owned(),
        nationality: country_name(&nationality_code),
        issuing_country: resolved_issuing,
        address: String::new(),
        issue_date: String::new(),
        expiry_date: format_mrz_expiry(&expiry_raw),
        note: String::new(),
        raw_data: format!("{l1_raw}\n{l2_raw}"),
        scan_status: ScanStatus::Success,
        status_message: String::new(),
        image_path: String::new(),
        scanned_at: now,
    })
}

fn extract_td3_header_and_name<'a>(l1_raw: &'a str, nationality_code: &str) -> (String, &'a str) {
    let at2 = fix_alpha(&l1_raw[2..5]).replace('<', "");
    let at1 = fix_alpha(&l1_raw[1..4]).replace('<', "");
    let at3 = if l1_raw.len() >= 6 {
        fix_alpha(&l1_raw[3..6]).replace('<', "")
    } else {
        String::new()
    };

    if (!nationality_code.is_empty() && at2 == nationality_code) || lookup_country(&at2).is_some() {
        return (at2, &l1_raw[5..]);
    }
    if (!nationality_code.is_empty() && at1 == nationality_code) || lookup_country(&at1).is_some() {
        return (at1, &l1_raw[4..]);
    }
    if !at3.is_empty()
        && ((!nationality_code.is_empty() && at3 == nationality_code)
            || lookup_country(&at3).is_some())
    {
        return (at3, &l1_raw[6..]);
    }
    (at2, &l1_raw[5..])
}

fn resolve_valid_optional(
    optional_raw: &str,
    optional_check: char,
    prefix_for_composite: &str,
    composite_check: char,
) -> Option<String> {
    let has_optional = !optional_raw.replace('<', "").is_empty();
    let has_numeric_opt_check = optional_check.is_ascii_digit();

    let matches = |candidate: &str| -> bool {
        if has_optional && has_numeric_opt_check && !verify_check_digit(candidate, optional_check) {
            return false;
        }
        let composite_input = format!("{prefix_for_composite}{candidate}{optional_check}");
        verify_check_digit(&composite_input, composite_check)
    };

    if matches(optional_raw) {
        return Some(optional_raw.to_owned());
    }

    let digits_fixed = fix_digits_preserve_angle(optional_raw);
    if digits_fixed != optional_raw && matches(&digits_fixed) {
        return Some(digits_fixed);
    }

    const PRIMARY_SWAPS: &[(char, &[char])] = &[
        ('O', &['0']),
        ('D', &['0']),
        ('Q', &['0']),
        ('I', &['1']),
        ('L', &['1']),
        ('T', &['1']),
        ('B', &['8']),
        ('S', &['5']),
        ('Z', &['2']),
        ('G', &['6']),
        ('U', &['V', '0']),
        ('Y', &['V']),
        ('V', &['U', 'Y']),
        ('7', &['1']),
        ('1', &['7']),
    ];

    const SECONDARY_SWAPS: &[(char, &[char])] = &[
        ('0', &['O', 'D', 'Q']),
        ('1', &['I', 'L']),
        ('8', &['B']),
        ('5', &['S']),
        ('2', &['Z']),
        ('6', &['G']),
    ];

    let bases: Vec<&str> = if digits_fixed == optional_raw {
        vec![optional_raw]
    } else {
        vec![optional_raw, digits_fixed.as_str()]
    };

    for swaps in [PRIMARY_SWAPS, SECONDARY_SWAPS] {
        for base in &bases {
            let chars: Vec<char> = base.chars().collect();
            for (i, &ch) in chars.iter().enumerate() {
                let Some((_, alts)) = swaps.iter().find(|(k, _)| *k == ch) else {
                    continue;
                };
                for &alt in *alts {
                    let mut candidate = chars.clone();
                    candidate[i] = alt;
                    let joined: String = candidate.into_iter().collect();
                    if matches(&joined) {
                        return Some(joined);
                    }
                }
            }
        }
    }

    None
}

fn try_parse_td1(lines: &[String], scanned_at: Option<DateTime<Utc>>) -> Option<ScanRecord> {
    for i in 0..lines.len().saturating_sub(2) {
        let Some(l1) = fit_data_line(&lines[i], 30) else {
            continue;
        };
        let Some(l2) = fit_data_line(&lines[i + 1], 30) else {
            continue;
        };
        let Some(l3) = fit_name_line(&lines[i + 2], 30, None) else {
            continue;
        };

        if !l1.starts_with('I') && !l1.starts_with('A') && !l1.starts_with('C') {
            continue;
        }

        let l1_bytes = l1.as_bytes();
        let l2_bytes = l2.as_bytes();

        let issuing_code = fix_alpha(&l1[2..5]).replace('<', "");
        let doc_no_field = fix_digits_preserve_angle(&l1[5..14]);
        let doc_check = fix_digit(l1_bytes[14] as char);
        let opt1 = &l1[15..30];

        let dob_raw = fix_digits(&l2[0..6]);
        let dob_check = fix_digit(l2_bytes[6] as char);
        let sex_char = l2_bytes[7] as char;
        let expiry_raw = fix_digits(&l2[8..14]);
        let expiry_check = fix_digit(l2_bytes[14] as char);
        let nat_code = fix_alpha(&l2[15..18]).replace('<', "");
        let opt2 = &l2[18..29];
        let composite_check = fix_digit(l2_bytes[29] as char);

        if !is_valid_date6(&dob_raw) || !is_valid_date6(&expiry_raw) {
            continue;
        }
        if !verify_check_digit(&doc_no_field, doc_check) {
            continue;
        }
        if !verify_check_digit(&dob_raw, dob_check) {
            continue;
        }
        if !verify_check_digit(&expiry_raw, expiry_check) {
            continue;
        }

        let composite_input =
            format!("{doc_no_field}{doc_check}{opt1}{dob_raw}{dob_check}{expiry_raw}{expiry_check}{opt2}");
        if !verify_check_digit(&composite_input, composite_check) {
            continue;
        }

        let full_name = parse_mrz_name(&l3, &issuing_code, &nat_code);
        if full_name.is_empty() {
            continue;
        }

        let opt1_digits = fix_digits(&opt1.replace('<', ""));
        let doc_number = find_12_digits(&opt1_digits)
            .unwrap_or_else(|| doc_no_field.replace('<', ""));

        let now = scanned_at.unwrap_or_else(Utc::now);
        let nat_lookup = if nat_code.is_empty() {
            issuing_code.as_str()
        } else {
            nat_code.as_str()
        };

        return Some(ScanRecord {
            id: None,
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdMrz,
            document_number: doc_number,
            old_id_number: String::new(),
            full_name,
            date_of_birth: format_mrz_dob(&dob_raw, now.year()),
            gender: parse_mrz_sex(sex_char).to_owned(),
            nationality: country_name(nat_lookup),
            issuing_country: if issuing_code.is_empty() {
                "VNM".to_owned()
            } else {
                issuing_code
            },
            address: String::new(),
            issue_date: String::new(),
            expiry_date: format_mrz_expiry(&expiry_raw),
            note: String::new(),
            raw_data: format!("{l1}\n{l2}\n{l3}"),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: now,
        });
    }
    None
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

fn sanitize_mrz_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        let mapped = match ch {
            ' ' => continue,
            '«' | '‹' | '(' | '[' | '{' | '≤' | '≪' | '〈' | '《' => '<',
            other => other.to_ascii_uppercase(),
        };
        if mapped.is_ascii_uppercase() || mapped.is_ascii_digit() || mapped == '<' {
            out.push(mapped);
        }
    }
    out
}

fn fit_data_line_candidates(line: &str, target: usize) -> Vec<String> {
    let mut candidates = Vec::new();
    if line.len() == target {
        candidates.push(line.to_owned());
        return candidates;
    }

    if let Some(single) = fit_data_line(line, target) {
        candidates.push(single);
    }

    if line.len() > target && line.len() <= target + 4 {
        let extra = line.len() - target;
        for offset in 0..=extra {
            let slice = line[offset..(offset + target)].to_owned();
            if !candidates.contains(&slice) {
                candidates.push(slice);
            }
        }
    }

    candidates
}

fn fit_data_line(line: &str, target: usize) -> Option<String> {
    if let Some(direct) = fit_length(line, target) {
        return Some(direct);
    }

    let diff = target as isize - line.len() as isize;
    if diff.abs() <= 5 {
        if let Some(re) = filler_tail_regex()
            && let Some(caps) = re.captures(line)
            && let (Some(full_match), Some(fillers), Some(suffix)) =
                (caps.get(0), caps.get(1), caps.get(2))
        {
            let new_filler_len = fillers.as_str().len() as isize + diff;
            if new_filler_len >= 1 {
                let prefix = &line[..full_match.start()];
                return Some(format!(
                    "{prefix}{}{}",
                    "<".repeat(new_filler_len as usize),
                    suffix.as_str()
                ));
            }
        }
        if diff > 0 && line.ends_with('<') {
            return Some(pad_right_angle(line, target));
        }
    }

    None
}

fn fit_name_line(line: &str, target: usize, must_start_with: Option<char>) -> Option<String> {
    if let Some(prefix) = must_start_with
        && !line.starts_with(prefix)
    {
        return None;
    }
    if !line.contains("<<") && line.bytes().filter(|&b| b == b'<').count() < 2 {
        return None;
    }

    let mut cleaned = line.to_owned();
    loop {
        let mut next = cleaned.clone();
        if let Some(re) = name_mid_kc_regex() {
            next = re
                .replace(&next, |caps: &regex::Captures<'_>| {
                    let total = caps.get(0).map_or(0, |m| m.as_str().len());
                    "<".repeat(total)
                })
                .into_owned();
        }
        if let Some(re) = name_tail_kc1_regex() {
            next = re
                .replace(&next, |caps: &regex::Captures<'_>| {
                    let total = caps.get(0).map_or(0, |m| m.as_str().len());
                    "<".repeat(total)
                })
                .into_owned();
        }
        if let Some(re) = name_tail_kc2_regex() {
            next = re
                .replace(&next, |caps: &regex::Captures<'_>| {
                    let total = caps.get(0).map_or(0, |m| m.as_str().len());
                    "<".repeat(total)
                })
                .into_owned();
        }
        if next == cleaned {
            break;
        }
        cleaned = next;
    }

    if cleaned.len() == target {
        return Some(cleaned);
    }
    if cleaned.len() < target && cleaned.len() >= 10 {
        return Some(pad_right_angle(&cleaned, target));
    }
    if cleaned.len() > target && cleaned.len() <= target + 12 {
        return Some(cleaned[..target].to_owned());
    }
    None
}

fn fit_length(line: &str, target: usize) -> Option<String> {
    if line.len() == target {
        return Some(line.to_owned());
    }
    if line.len() + 1 == target || line.len() + 2 == target {
        if line.ends_with('<') {
            return Some(pad_right_angle(line, target));
        }
        return None;
    }
    if line.len() == target + 1 || line.len() == target + 2 {
        let trimmed_end = &line[..target];
        if trimmed_end.starts_with('P')
            || trimmed_end.starts_with('I')
            || trimmed_end.contains("<<")
        {
            return Some(trimmed_end.to_owned());
        }
        return Some(line[(line.len() - target)..].to_owned());
    }
    None
}

fn pad_right_angle(s: &str, target: usize) -> String {
    if s.len() >= target {
        return s.to_owned();
    }
    let mut out = String::with_capacity(target);
    out.push_str(s);
    for _ in 0..(target - s.len()) {
        out.push('<');
    }
    out
}

fn try_fix_passport_number(raw: &str, expected_check: char) -> Option<String> {
    let chars: Vec<char> = raw.chars().collect();
    for prefix_len in 0..=2 {
        let mut candidate = chars.clone();
        for ch in candidate.iter_mut().skip(prefix_len) {
            if *ch != '<' {
                *ch = fix_digit(*ch);
            }
        }
        let joined: String = candidate.into_iter().collect();
        if verify_check_digit(&joined, expected_check) {
            return Some(joined);
        }
    }

    const SWAPS: &[(char, char)] = &[
        ('O', '0'),
        ('0', 'O'),
        ('I', '1'),
        ('1', 'I'),
        ('B', '8'),
        ('8', 'B'),
        ('S', '5'),
        ('5', 'S'),
        ('Z', '2'),
        ('2', 'Z'),
    ];
    for (i, &ch) in chars.iter().enumerate() {
        let Some(&(_, alt)) = SWAPS.iter().find(|(k, _)| *k == ch) else {
            continue;
        };
        let mut candidate = chars.clone();
        candidate[i] = alt;
        let joined: String = candidate.into_iter().collect();
        if verify_check_digit(&joined, expected_check) {
            return Some(joined);
        }
    }
    None
}

const fn fix_digit(ch: char) -> char {
    match ch {
        'O' | 'Q' | 'D' => '0',
        'I' | 'L' | 'T' => '1',
        'Z' => '2',
        'S' => '5',
        'G' => '6',
        'B' => '8',
        other => other,
    }
}

fn fix_digits(s: &str) -> String {
    s.chars().map(fix_digit).collect()
}

fn fix_digits_preserve_angle(s: &str) -> String {
    s.chars()
        .map(|c| if c == '<' { '<' } else { fix_digit(c) })
        .collect()
}

fn fix_alpha(s: &str) -> String {
    s.chars()
        .map(|ch| match ch {
            '0' => 'O',
            '1' => 'I',
            '5' => 'S',
            '8' => 'B',
            other => other,
        })
        .collect()
}

fn is_valid_date6(yymmdd: &str) -> bool {
    if yymmdd.len() != 6 || !yymmdd.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mm = yymmdd[2..4].parse::<u32>().unwrap_or(0);
    let dd = yymmdd[4..6].parse::<u32>().unwrap_or(0);
    (1..=12).contains(&mm) && (1..=31).contains(&dd)
}

fn format_mrz_dob(yymmdd: &str, current_year: i32) -> String {
    let yy = yymmdd[0..2].parse::<i32>().unwrap_or(0);
    let mm = &yymmdd[2..4];
    let dd = &yymmdd[4..6];
    let current_year_short = current_year % 100;
    let year = if yy <= current_year_short {
        2000 + yy
    } else {
        1900 + yy
    };
    format!("{dd}/{mm}/{year}")
}

fn format_mrz_expiry(yymmdd: &str) -> String {
    let yy = yymmdd[0..2].parse::<i32>().unwrap_or(0);
    let mm = &yymmdd[2..4];
    let dd = &yymmdd[4..6];
    let year = if yy >= 80 { 1900 + yy } else { 2000 + yy };
    format!("{dd}/{mm}/{year}")
}

const fn parse_mrz_sex(ch: char) -> &'static str {
    match ch {
        'M' => "Nam",
        'F' => "Nữ",
        _ => "",
    }
}

fn parse_mrz_name(field: &str, issuing_country: &str, nationality: &str) -> String {
    let is_vietnamese = issuing_country == "VNM" || nationality == "VNM";
    let mut body = field.trim_end_matches('<').to_owned();
    if body.is_empty() {
        return String::new();
    }

    if is_vietnamese && !body.contains("<<") && body.contains("KK") {
        body = body.replacen("KK", "<<", 1);
    }

    if !body.contains("<<") && body.contains('<') {
        body = repair_broken_name_separator(&body);
    }

    let parts: Vec<&str> = body.split("<<").collect();
    let surname_tokens = parts
        .first()
        .map(|p| {
            let fixed = fix_alpha(p);
            let raw: Vec<&str> = fixed.split('<').collect();
            clean_mrz_name_tokens(&raw, is_vietnamese)
        })
        .unwrap_or_default();

    let given_tokens = if parts.len() > 1 {
        let joined = parts[1..].join("<");
        let fixed = fix_alpha(&joined);
        let raw: Vec<&str> = fixed.split('<').collect();
        clean_mrz_name_tokens(&raw, is_vietnamese)
    } else {
        Vec::new()
    };

    let mut combined: Vec<String> = surname_tokens
        .into_iter()
        .chain(given_tokens)
        .filter(|p| !p.is_empty())
        .collect();

    while combined.len() > 1 {
        let is_filler_noise = combined.last().is_some_and(|last| {
            (last.len() >= 2 && last.bytes().all(|b| b == b'K' || b == b'C'))
                || (is_vietnamese && (last == "K" || last == "C"))
        });
        if !is_filler_noise {
            break;
        }
        combined.pop();
    }

    combined.join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn repair_broken_name_separator(body: &str) -> String {
    let mut tokens: Vec<String> = body
        .split('<')
        .filter(|t| !t.is_empty())
        .map(str::to_owned)
        .collect();
    if tokens.len() < 2 {
        return body.to_owned();
    }

    let first = fix_alpha(&tokens[0]);
    let second = fix_alpha(&tokens[1]);

    if first.len() >= 2 && first.ends_with('K') && !has_impossible_leading_k(&second) {
        tokens[0] = first[..first.len() - 1].to_owned();
        return format!("{}<<{}", tokens[0], tokens[1..].join("<"));
    }

    if second.len() >= 2 && second.starts_with('K') {
        tokens[1] = second[1..].to_owned();
        return format!("{}<<{}", tokens[0], tokens[1..].join("<"));
    }

    body.to_owned()
}

fn has_impossible_leading_k(word: &str) -> bool {
    let bytes = word.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'K' {
        return false;
    }
    matches!(
        bytes[1],
        b'B' | b'C' | b'D' | b'F' | b'G' | b'J' | b'M' | b'P' | b'Q' | b'S' | b'T' | b'V' | b'X' | b'Z' | b'K'
    )
}

fn is_valid_vietnamese_syllable(word: &str) -> bool {
    if word.is_empty() || word.len() > 7 {
        return false;
    }
    vietnamese_syllable_regex().is_some_and(|re| re.is_match(word))
}

fn split_merged_vietnamese_token(token: &str, depth: usize) -> Vec<String> {
    if is_valid_vietnamese_syllable(token) || depth >= 3 {
        return vec![token.to_owned()];
    }

    let patterns = [
        merged_kk_regex(),
        merged_k_regex(),
        merged_c_regex(),
        merged_cc_ck_kc_regex(),
    ];

    for re in patterns.into_iter().flatten() {
        let matches: Vec<_> = re.find_iter(token).collect();
        for m in matches.into_iter().rev() {
            if m.start() == 0 || m.end() == token.len() {
                continue;
            }
            let left = &token[..m.start()];
            let right = &token[m.end()..];
            if !is_valid_vietnamese_syllable(left) {
                continue;
            }
            if is_valid_vietnamese_syllable(right) {
                return vec![left.to_owned(), right.to_owned()];
            }
            let right_split = split_merged_vietnamese_token(right, depth + 1);
            if right_split.len() > 1
                && right_split
                    .iter()
                    .all(|part| is_valid_vietnamese_syllable(part))
            {
                let mut out = Vec::with_capacity(1 + right_split.len());
                out.push(left.to_owned());
                out.extend(right_split);
                return out;
            }
        }
    }

    vec![token.to_owned()]
}

fn clean_mrz_name_tokens(raw_tokens: &[&str], is_vietnamese: bool) -> Vec<String> {
    let mut result = Vec::new();
    for raw in raw_tokens {
        let mut token = raw.trim().to_owned();
        if token.is_empty() {
            continue;
        }
        if is_vietnamese {
            while token.len() >= 3 && token.ends_with('K') {
                token.pop();
            }
            while token.len() >= 3 && has_impossible_leading_k(&token) {
                token.remove(0);
            }
            if !token.is_empty() {
                result.extend(split_merged_vietnamese_token(&token, 0));
            }
        } else {
            result.push(token);
        }
    }
    result
}

fn filler_tail_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(<{3,})([A-Z0-9<])$").ok())
        .as_ref()
}

fn name_mid_kc_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(<+)[KC]+(<+)$").ok())
        .as_ref()
}

fn name_tail_kc1_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(<{2,})[KC]+$").ok())
        .as_ref()
}

fn name_tail_kc2_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(<+)[KC]{2,}$").ok())
        .as_ref()
}

fn vietnamese_syllable_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:NGH|NG|NH|CH|GH|GI|KH|PH|QU|TH|TR|[BCDGHKLMNPQRSTVX])?[AEIOUY]{1,3}(?:CH|NG|NH|[CMNPT])?$",
        )
        .ok()
    })
    .as_ref()
}

fn merged_kk_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"KK").ok()).as_ref()
}

fn merged_k_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"K").ok()).as_ref()
}

fn merged_c_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"C").ok()).as_ref()
}

fn merged_cc_ck_kc_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"CC|CK|KC").ok()).as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn build_td3_line2(
        doc9: &str,
        nat: &str,
        dob: &str,
        sex: char,
        exp: &str,
        opt14: &str,
    ) -> String {
        let c1 = compute_check_digit(doc9).unwrap_or(0);
        let c2 = compute_check_digit(dob).unwrap_or(0);
        let c3 = compute_check_digit(exp).unwrap_or(0);
        let c4 = compute_check_digit(opt14).unwrap_or(0);
        let composite_in = format!("{doc9}{c1}{dob}{c2}{exp}{c3}{opt14}{c4}");
        let c5 = compute_check_digit(&composite_in).unwrap_or(0);
        format!("{doc9}{c1}{nat}{dob}{c2}{sex}{exp}{c3}{opt14}{c4}{c5}")
    }

    #[test]
    fn parses_valid_td3_passport_mrz() {
        let fixed_time = Utc.with_ymd_and_hms(2025, 6, 1, 12, 0, 0).single();
        let l1 = "P<VNMNGUYEN<<VAN<A<<<<<<<<<<<<<<<<<<<<<<<<<<";
        let l2 = build_td3_line2("C1234567<", "VNM", "950515", 'M', "330515", "079095001234<<");
        let ocr = format!("PASSPORT\n{l1}\n{l2}");

        let rec = parse_from_ocr_text(&ocr, true, true, fixed_time);
        assert!(rec.is_some());
        if let Some(rec) = rec {
            assert_eq!(rec.document_type, DocumentType::Passport);
            assert_eq!(rec.scan_source, ScanSource::PassportMrz);
            assert_eq!(rec.document_number, "C1234567");
            assert_eq!(rec.old_id_number, "079095001234");
            assert_eq!(rec.full_name, "NGUYEN VAN A");
            assert_eq!(rec.date_of_birth, "15/05/1995");
            assert_eq!(rec.gender, "Nam");
            assert_eq!(rec.nationality, "Việt Nam");
            assert_eq!(rec.issuing_country, "VNM");
            assert_eq!(rec.expiry_date, "15/05/2033");
        }
    }

    #[test]
    fn repairs_vietnamese_name_ocr_noise_and_dropped_angle() {
        let fixed_time = Utc.with_ymd_and_hms(2025, 6, 1, 12, 0, 0).single();
        // Dropped `<` after P (`PVNM...`), `KK` for `<<`, merged `THUCHOAI`
        let l1 = "PVNMTAKKTHI<THUCHOAI<<<<<<<<<<<<<<<<<<<<<<<";
        let l2 = build_td3_line2("P01234567", "VNM", "880914", 'F', "330914", "<<<<<<<<<<<<<<");
        let ocr = format!("{l1}\n{l2}");

        let rec = parse_from_ocr_text(&ocr, true, true, fixed_time);
        assert!(rec.is_some());
        if let Some(rec) = rec {
            assert_eq!(rec.full_name, "TA THI THU HOAI");
            assert_eq!(rec.gender, "Nữ");
        }
    }

    #[test]
    fn parses_valid_td1_vietnam_cccd_mrz() {
        let fixed_time = Utc.with_ymd_and_hms(2025, 6, 1, 12, 0, 0).single();
        let doc9 = "198004411";
        let c_doc = compute_check_digit(doc9).unwrap_or(0);
        let opt1 = "048198004411<<<";
        let l1 = format!("IDVNM{doc9}{c_doc}{opt1}");

        let dob = "980415";
        let c_dob = compute_check_digit(dob).unwrap_or(0);
        let exp = "380415";
        let c_exp = compute_check_digit(exp).unwrap_or(0);
        let opt2 = "<<<<<<<<<<<";
        let comp_in = format!("{doc9}{c_doc}{opt1}{dob}{c_dob}{exp}{c_exp}{opt2}");
        let c_comp = compute_check_digit(&comp_in).unwrap_or(0);
        let l2 = format!("{dob}{c_dob}F{exp}{c_exp}VNM{opt2}{c_comp}");
        let l3 = "TRAN<<THI<MAI<<<<<<<<<<<<<<<<<";

        let ocr = format!("{l1}\n{l2}\n{l3}");
        let rec = parse_from_ocr_text(&ocr, true, true, fixed_time);
        assert!(rec.is_some());
        if let Some(rec) = rec {
            assert_eq!(rec.document_type, DocumentType::Cccd);
            assert_eq!(rec.scan_source, ScanSource::CccdMrz);
            assert_eq!(rec.document_number, "048198004411");
            assert_eq!(rec.full_name, "TRAN THI MAI");
            assert_eq!(rec.date_of_birth, "15/04/1998");
            assert_eq!(rec.expiry_date, "15/04/2038");
            assert_eq!(rec.gender, "Nữ");
            assert_eq!(rec.nationality, "Việt Nam");
        }
    }

    #[test]
    fn rejects_invalid_check_digit() {
        let l1 = "P<VNMNGUYEN<<VAN<A<<<<<<<<<<<<<<<<<<<<<<<<<<";
        let l2 = "C1234567<9VNM9505159M3305159079095001234<<99";
        let ocr = format!("{l1}\n{l2}");
        assert!(parse_from_ocr_text(&ocr, true, true, None).is_none());
    }
}
