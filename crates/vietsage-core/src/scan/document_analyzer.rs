//! Platform-agnostic document analysis pipeline for QR codes, 1D/2D barcodes,
//! ICAO MRZ, and VNeID OCR.
//!
//! On Android, ML Kit extracts raw barcodes and OCR text blocks/lines and passes
//! them into [`analyze_detections`] so all parsing, stitching, and classification
//! logic lives in Rust.

use std::collections::HashSet;
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::scan::model::{DocumentType, ScanRecord, ScanSource, ScanStatus};
use crate::scan::parsers::{cccd_qr, mrz, vneid_ocr};

/// Barcode / 2D code symbology mirroring Google ML Kit `BarcodeFormat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarcodeFormat {
    /// QR Code.
    QrCode,
    /// Code 128.
    Code128,
    /// Code 39.
    Code39,
    /// Code 93.
    Code93,
    /// Codabar.
    Codabar,
    /// EAN-13.
    Ean13,
    /// EAN-8.
    Ean8,
    /// UPC-A.
    Upca,
    /// UPC-E.
    Upce,
    /// Interleaved 2 of 5 (ITF).
    Itf,
    /// PDF417.
    Pdf417,
    /// Aztec.
    Aztec,
    /// Data Matrix.
    DataMatrix,
    /// Any other or unknown barcode format.
    #[default]
    Unknown,
}

/// Raw barcode detection passed from the camera / gallery ML Kit layer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedBarcode {
    /// Raw UTF-8 or binary bytes decoded from the barcode, if available.
    #[serde(default)]
    pub raw_bytes: Option<Vec<u8>>,
    /// Raw string value reported by the scanner.
    #[serde(default)]
    pub raw_value: Option<String>,
    /// Display string value reported by the scanner.
    #[serde(default)]
    pub display_value: Option<String>,
    /// Detected barcode symbology.
    #[serde(default)]
    pub format: BarcodeFormat,
}

/// Bounding rectangle of a single OCR text line in image coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrBoundingBox {
    /// Left X coordinate.
    pub left: f32,
    /// Top Y coordinate.
    pub top: f32,
    /// Right X coordinate.
    pub right: f32,
    /// Bottom Y coordinate.
    pub bottom: f32,
}

impl OcrBoundingBox {
    /// Vertical center of the bounding box.
    #[must_use]
    pub fn center_y(self) -> f32 {
        (self.top + self.bottom) * 0.5
    }

    /// Height of the bounding box.
    #[must_use]
    pub fn height(self) -> f32 {
        (self.bottom - self.top).abs()
    }
}

/// Single OCR line with its geometric bounding box.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrTextLine {
    /// Recognized text content of the line.
    pub text: String,
    /// Bounding box in image coordinates.
    pub bounding_box: OcrBoundingBox,
}

/// Recognized OCR payload from a static image or camera frame.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrInput {
    /// Full concatenated text returned by ML Kit `RecognizedText.text`.
    #[serde(default)]
    pub full_text: String,
    /// Individual OCR lines with bounding boxes for geometric row stitching.
    #[serde(default)]
    pub lines: Vec<OcrTextLine>,
}

/// Result returned when analyzing a single static image.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImageAnalysisResult {
    /// All decoded records found in the image.
    #[serde(default)]
    pub records: Vec<ScanRecord>,
    /// Optional warning message when no records were decoded (e.g., encrypted VNeID QR).
    #[serde(default)]
    pub warning_message: Option<String>,
}

impl ImageAnalysisResult {
    /// Returns `true` when at least one [`ScanRecord`] was decoded.
    #[must_use]
    pub fn has_records(&self) -> bool {
        !self.records.is_empty()
    }
}

/// Analyzes barcode and OCR detections from a single static image and returns
/// all decoded records (CCCD/Passport QR -> MRZ / VNeID OCR fallback -> generic barcodes).
#[must_use]
pub fn analyze_detections(
    barcodes: &[DetectedBarcode],
    ocr_input: Option<&OcrInput>,
    include_ocr_fallback: bool,
    scanned_at: Option<DateTime<Utc>>,
) -> ImageAnalysisResult {
    let mut records = Vec::new();
    let mut seen_raw = HashSet::new();
    let mut warning_message: Option<String> = None;
    let mut generic_barcodes: Vec<(&DetectedBarcode, String)> = Vec::new();

    for barcode in barcodes {
        let raw = decode_barcode_text(barcode).trim().to_owned();
        if raw.is_empty() || !seen_raw.insert(raw.clone()) {
            continue;
        }

        let cccd_result = cccd_qr::parse_cccd_qr(&raw, scanned_at);
        match cccd_result.status {
            cccd_qr::CccdQrStatus::Success => {
                if let Some(mut rec) = cccd_result.record {
                    rec.scan_source = ScanSource::Gallery;
                    records.push(rec);
                }
            }
            cccd_qr::CccdQrStatus::VneidEncryptedQr
            | cccd_qr::CccdQrStatus::MalformedDocumentQr => {
                if warning_message.is_none() {
                    warning_message = cccd_result.message;
                }
            }
            cccd_qr::CccdQrStatus::Invalid => {
                generic_barcodes.push((barcode, raw));
            }
        }
    }

    if records.is_empty()
        && include_ocr_fallback
        && let Some(ocr) = ocr_input
    {
        let stitched = extract_stitched_ocr_text(&ocr.lines, &ocr.full_text);
        if !stitched.trim().is_empty() {
            if let Some(mut mrz_rec) = mrz::parse_from_ocr_text(&stitched, true, true, scanned_at) {
                mrz_rec.scan_source = ScanSource::Gallery;
                records.push(cccd_qr::sanitize_cccd_record_for_bca(mrz_rec));
            } else if let Some(mut ocr_rec) =
                vneid_ocr::parse_from_ocr_text(&ocr.full_text, scanned_at)
            {
                ocr_rec.scan_source = ScanSource::Gallery;
                records.push(ocr_rec);
            }
        }
    }

    for (barcode, raw) in generic_barcodes {
        if raw.is_empty() {
            continue;
        }
        records.push(build_generic_barcode_record(
            &raw,
            barcode.format,
            false,
            scanned_at,
        ));
    }

    let final_warning = if records.is_empty() {
        warning_message
    } else {
        None
    };

    ImageAnalysisResult {
        records,
        warning_message: final_warning,
    }
}

/// Returns `true` when an image clearly contains a QR/barcode, MRZ zone, or
/// CCCD/Passport/VNeID text even though full decoding failed.
#[must_use]
pub fn looks_like_document_or_code(
    ocr_text: &str,
    barcode_count: usize,
    has_vneid_encrypted_qr: bool,
) -> bool {
    if has_vneid_encrypted_qr || barcode_count > 0 {
        return true;
    }

    let trimmed = ocr_text.trim();
    if trimmed.is_empty() {
        return false;
    }

    let upper = trimmed.to_uppercase();
    if upper.contains("<<")
        || upper.contains('«')
        || upper.contains('‹')
        || mrz_header_regex().is_some_and(|re| re.is_match(&upper))
    {
        return true;
    }

    if id_digits_regex().is_some_and(|re| re.is_match(&upper))
        || passport_token_regex().is_some_and(|re| re.is_match(&upper))
        || calendar_date_regex().is_some_and(|re| re.is_match(&upper))
    {
        return true;
    }

    let lower = trimmed.to_lowercase();
    const KEYWORDS: &[&str] = &[
        "passport",
        "passp0rt",
        "hộ chiếu",
        "ho chieu",
        "căn cước",
        "can cuoc",
        "cmnd",
        "chứng minh",
        "chung minh",
        "citizen",
        "identity",
        "họ và tên",
        "ho va ten",
        "full name",
        "surname",
        "given name",
        "ngày sinh",
        "ngay sinh",
        "date of birth",
        "giới tính",
        "gioi tinh",
        "quốc tịch",
        "quoc tich",
        "nationality",
        "nơi thường trú",
        "noi thuong tru",
        "quê quán",
        "que quan",
        "place of residence",
        "place of origin",
        "có giá trị",
        "co gia tri",
        "date of expiry",
        "ngày cấp",
        "ngay cap",
        "date of issue",
        "cộng hòa",
        "cong hoa",
        "độc lập",
        "doc lap",
        "việt nam",
        "viet nam",
        "vietnam",
        "socialist",
        "republic",
        "vneid",
    ];
    KEYWORDS.iter().any(|kw| lower.contains(kw))
}

/// Decodes text from a [`DetectedBarcode`], preferring strict UTF-8 `raw_bytes`
/// before falling back to `raw_value` or `display_value`.
#[must_use]
pub fn decode_barcode_text(barcode: &DetectedBarcode) -> String {
    if let Some(ref bytes) = barcode.raw_bytes
        && !bytes.is_empty()
        && let Ok(utf8_str) = std::str::from_utf8(bytes)
    {
        let cleaned = clean_barcode_text(utf8_str);
        if !cleaned.trim().is_empty() {
            return cleaned;
        }
    }
    let fallback = barcode
        .raw_value
        .as_deref()
        .or(barcode.display_value.as_deref())
        .unwrap_or("");
    clean_barcode_text(fallback)
}

fn clean_barcode_text(input: &str) -> String {
    input
        .chars()
        .filter(|&c| !matches!(c, '\u{FEFF}' | '\u{200B}'..='\u{200D}' | '\0'))
        .collect()
}

/// Stitches horizontally fragmented OCR lines into logical rows sorted top-to-bottom,
/// then appends `fallback_text` so downstream parsers see both stitched and raw views.
#[must_use]
pub fn extract_stitched_ocr_text(lines: &[OcrTextLine], fallback_text: &str) -> String {
    if lines.is_empty() {
        return fallback_text.to_owned();
    }

    let mut sorted: Vec<&OcrTextLine> = lines.iter().collect();
    sorted.sort_by(|a, b| {
        a.bounding_box
            .center_y()
            .total_cmp(&b.bounding_box.center_y())
    });

    let mut rows: Vec<Vec<&OcrTextLine>> = Vec::new();
    for line in sorted {
        let cy = line.bounding_box.center_y();
        let h = line.bounding_box.height().clamp(8.0, 200.0);

        let mut matched_idx: Option<usize> = None;
        for (idx, row) in rows.iter().enumerate() {
            if let Some(first) = row.first() {
                let rcy = first.bounding_box.center_y();
                let rh = first.bounding_box.height().clamp(8.0, 200.0);
                if (cy - rcy).abs() <= ((h + rh) * 0.5) * 0.6 {
                    matched_idx = Some(idx);
                    break;
                }
            }
        }

        if let Some(idx) = matched_idx {
            rows[idx].push(line);
        } else {
            rows.push(vec![line]);
        }
    }

    let stitched_rows: Vec<String> = rows
        .into_iter()
        .map(|mut row| {
            row.sort_by(|a, b| a.bounding_box.left.total_cmp(&b.bounding_box.left));
            row.into_iter()
                .map(|l| l.text.trim())
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_owned()
        })
        .filter(|s| !s.is_empty())
        .collect();

    if stitched_rows.is_empty() {
        return fallback_text.to_owned();
    }

    let stitched = stitched_rows.join("\n");
    if fallback_text.is_empty() {
        stitched
    } else {
        format!("{stitched}\n{fallback_text}")
    }
}

/// Builds a [`ScanRecord`] for a generic 1D/2D barcode (or a 1D passport barcode hint).
#[must_use]
pub fn build_generic_barcode_record(
    raw: &str,
    format: BarcodeFormat,
    is_live_stream: bool,
    scanned_at: Option<DateTime<Utc>>,
) -> ScanRecord {
    let format_label = format_barcode_name(format);
    let upper = raw.to_uppercase();
    let is_likely_passport_barcode = format != BarcodeFormat::QrCode
        && passport_1d_regex().is_some_and(|re| re.is_match(&upper));

    let scan_source = if is_live_stream {
        ScanSource::Barcode
    } else {
        ScanSource::Gallery
    };
    let now = scanned_at.unwrap_or_else(Utc::now);

    if is_likely_passport_barcode {
        return ScanRecord {
            id: None,
            document_type: DocumentType::Passport,
            scan_source,
            document_number: upper,
            old_id_number: String::new(),
            full_name: String::new(),
            date_of_birth: String::new(),
            gender: String::new(),
            nationality: String::new(),
            issuing_country: String::new(),
            address: String::new(),
            issue_date: String::new(),
            expiry_date: String::new(),
            note: format!(
                "Quét từ mã vạch ({format_label}). Để lấy đủ Họ tên & Ngày sinh, lia cam vào 2 dòng <<< cuối trang hộ chiếu."
            ),
            raw_data: raw.to_owned(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: now,
        };
    }

    ScanRecord {
        id: None,
        document_type: DocumentType::Barcode,
        scan_source,
        document_number: raw.to_owned(),
        old_id_number: String::new(),
        full_name: format_label.to_owned(),
        date_of_birth: String::new(),
        gender: String::new(),
        nationality: String::new(),
        issuing_country: String::new(),
        address: String::new(),
        issue_date: String::new(),
        expiry_date: String::new(),
        note: String::new(),
        raw_data: raw.to_owned(),
        scan_status: ScanStatus::Success,
        status_message: String::new(),
        image_path: String::new(),
        scanned_at: now,
    }
}

/// Returns the Vietnamese display name for a [`BarcodeFormat`].
#[must_use]
pub const fn format_barcode_name(format: BarcodeFormat) -> &'static str {
    match format {
        BarcodeFormat::QrCode => "QR Code",
        BarcodeFormat::Code128 => "Mã vạch Code 128",
        BarcodeFormat::Code39 => "Mã vạch Code 39",
        BarcodeFormat::Code93 => "Mã vạch Code 93",
        BarcodeFormat::Codabar => "Mã vạch Codabar",
        BarcodeFormat::Ean13 => "Mã vạch EAN-13",
        BarcodeFormat::Ean8 => "Mã vạch EAN-8",
        BarcodeFormat::Upca => "Mã vạch UPC-A",
        BarcodeFormat::Upce => "Mã vạch UPC-E",
        BarcodeFormat::Itf => "Mã vạch ITF",
        BarcodeFormat::Pdf417 => "Mã PDF417",
        BarcodeFormat::Aztec => "Mã Aztec",
        BarcodeFormat::DataMatrix => "Mã DataMatrix",
        BarcodeFormat::Unknown => "Mã vạch / QR",
    }
}

fn mrz_header_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(?:IDVNM|P<[A-Z]{2,3}|PM[A-Z]{2,3})\b").ok())
        .as_ref()
}

fn id_digits_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b\d{8,12}\b").ok())
        .as_ref()
}

fn passport_token_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b[A-Z]{1,2}\d{7,8}\b").ok())
        .as_ref()
}

fn calendar_date_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b[0-3]\d[/.\-][0-1]\d[/.\-](?:19|20)\d{2}\b").ok())
        .as_ref()
}

fn passport_1d_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[A-Z]\d{7,8}$").ok())
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analyzes_cccd_qr_and_deduplicates_identical_barcodes() {
        let payload = "079095001234||Nguyễn Văn An|15051995|Nam|TP.HCM|10012022";
        let barcodes = vec![
            DetectedBarcode {
                raw_bytes: Some(payload.as_bytes().to_vec()),
                raw_value: None,
                display_value: None,
                format: BarcodeFormat::QrCode,
            },
            DetectedBarcode {
                raw_bytes: None,
                raw_value: Some(payload.to_owned()),
                display_value: None,
                format: BarcodeFormat::QrCode,
            },
        ];

        let res = analyze_detections(&barcodes, None, true, None);
        assert!(res.has_records());
        assert_eq!(res.records.len(), 1);
        assert_eq!(res.records[0].scan_source, ScanSource::Gallery);
        assert_eq!(res.records[0].document_number, "079095001234");
        assert!(res.warning_message.is_none());
    }

    #[test]
    fn stitches_horizontal_ocr_lines_into_rows() {
        let lines = vec![
            OcrTextLine {
                text: "VAN<A<<<<<".to_owned(),
                bounding_box: OcrBoundingBox {
                    left: 200.0,
                    top: 10.0,
                    right: 350.0,
                    bottom: 30.0,
                },
            },
            OcrTextLine {
                text: "P<VNMNGUYEN<<".to_owned(),
                bounding_box: OcrBoundingBox {
                    left: 10.0,
                    top: 12.0,
                    right: 190.0,
                    bottom: 32.0,
                },
            },
        ];

        let stitched = extract_stitched_ocr_text(&lines, "");
        assert_eq!(stitched, "P<VNMNGUYEN<< VAN<A<<<<<");
    }

    #[test]
    fn detects_passport_1d_barcode_and_document_heuristics() {
        let rec = build_generic_barcode_record("C7781258", BarcodeFormat::Code128, true, None);
        assert_eq!(rec.document_type, DocumentType::Passport);
        assert_eq!(rec.document_number, "C7781258");
        assert!(rec.note.contains("Mã vạch Code 128"));

        assert!(looks_like_document_or_code("CĂN CƯỚC CÔNG DÂN", 0, false));
        assert!(looks_like_document_or_code("", 1, false));
        assert!(!looks_like_document_or_code("Hello coffee shop", 0, false));
    }
}
