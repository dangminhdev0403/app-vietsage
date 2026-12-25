//! Excel (`.xlsx`) and RFC-4180 CSV export for scanned document records.

use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;
use rust_xlsxwriter::{Color, Format, FormatAlign, Workbook};

use crate::error::{CoreError, CoreResult};
use crate::scan::model::ScanRecord;

/// Column headers exported in both Excel and CSV files (exact match with Flutter).
pub const EXPORT_HEADERS: [&str; 14] = [
    "STT",
    "Trạng thái",
    "Loại giấy tờ",
    "Nguồn quét",
    "Số CCCD / Hộ chiếu",
    "Số CMND cũ / Định danh",
    "Họ và tên",
    "Ngày sinh",
    "Giới tính",
    "Quốc tịch",
    "Ngày cấp",
    "Có giá trị đến",
    "Ghi chú / Chi tiết",
    "Thời gian quét",
];

const COLUMN_WIDTHS: [f64; 14] = [
    6.0, 14.0, 18.0, 22.0, 20.0, 18.0, 26.0, 14.0, 11.0, 16.0, 14.0, 14.0, 28.0, 20.0,
];

fn row_values(index: usize, record: &ScanRecord) -> [String; 14] {
    let mut notes = Vec::new();
    if !record.note.trim().is_empty() {
        notes.push(record.note.trim());
    }
    if !record.status_message.trim().is_empty() {
        notes.push(record.status_message.trim());
    }
    let note_or_detail = notes.join(" | ");

    [
        (index + 1).to_string(),
        record.scan_status.label().to_owned(),
        if record.is_failed() {
            "Quét lỗi".to_owned()
        } else {
            record.document_type.label().to_owned()
        },
        record.scan_source.label().to_owned(),
        record.document_number.clone(),
        record.old_id_number.clone(),
        record.full_name.clone(),
        record.date_of_birth.clone(),
        record.gender.clone(),
        record.nationality.clone(),
        record.issue_date.clone(),
        record.expiry_date.clone(),
        note_or_detail,
        record.scanned_at.format("%d/%m/%Y %H:%M:%S").to_string(),
    ]
}

/// Generates RFC-4180 CSV content prefixed with a UTF-8 BOM so Microsoft Excel
/// on Windows renders Vietnamese diacritics cleanly.
#[must_use]
pub fn build_csv_content(records: &[ScanRecord]) -> String {
    let mut out = String::from('\u{FEFF}');
    let header_line = EXPORT_HEADERS
        .iter()
        .map(|h| escape_csv(h))
        .collect::<Vec<_>>()
        .join(",");
    out.push_str(&header_line);
    out.push('\n');

    for (index, record) in records.iter().enumerate() {
        let row = row_values(index, record);
        let line = row
            .iter()
            .map(|v| escape_csv(v))
            .collect::<Vec<_>>()
            .join(",");
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn escape_csv(value: &str) -> String {
    let needs_quote = value.contains(',')
        || value.contains('"')
        || value.contains('\n')
        || value.contains('\r');
    if !needs_quote {
        return value.to_owned();
    }
    format!("\"{}\"", value.replace('"', "\"\""))
}

/// Generates an `.xlsx` binary workbook with a styled teal header row (`#0F766E`).
///
/// # Errors
///
/// Returns [`CoreError::Excel`] if `rust_xlsxwriter` fails to construct or serialize the workbook.
pub fn build_excel_bytes(records: &[ScanRecord]) -> CoreResult<Vec<u8>> {
    let mut workbook = Workbook::new();
    let worksheet = workbook.add_worksheet();
    worksheet.set_name("VietSage_Scan").map_err(xlsx_err)?;

    let header_format = Format::new()
        .set_bold()
        .set_font_color(Color::White)
        .set_background_color(Color::RGB(0x0F766E))
        .set_align(FormatAlign::Center)
        .set_align(FormatAlign::VerticalCenter);

    for (col, header) in EXPORT_HEADERS.iter().enumerate() {
        worksheet
            .write_string_with_format(0, col as u16, *header, &header_format)
            .map_err(xlsx_err)?;
    }

    for (index, record) in records.iter().enumerate() {
        let values = row_values(index, record);
        let row_idx = (index + 1) as u32;
        for (col, value) in values.iter().enumerate() {
            worksheet
                .write_string(row_idx, col as u16, value)
                .map_err(xlsx_err)?;
        }
    }

    for (col, width) in COLUMN_WIDTHS.iter().enumerate() {
        worksheet
            .set_column_width(col as u16, *width)
            .map_err(xlsx_err)?;
    }

    workbook.save_to_buffer().map_err(xlsx_err)
}

/// Writes an `.xlsx` export file (`VietSage_Scan_YYYYMMDD_HHMMSS.xlsx`) inside `dir`.
///
/// # Errors
///
/// Returns [`CoreError::Excel`] or [`CoreError::Io`] on serialization or filesystem failure.
pub fn save_excel_file(records: &[ScanRecord], dir: &Path) -> CoreResult<PathBuf> {
    let filename = format!("VietSage_Scan_{}.xlsx", Utc::now().format("%Y%m%d_%H%M%S"));
    let path = dir.join(filename);
    let bytes = build_excel_bytes(records)?;
    fs::write(&path, bytes)?;
    Ok(path)
}

/// Writes a UTF-8 BOM `.csv` export file (`VietSage_Scan_YYYYMMDD_HHMMSS.csv`) inside `dir`.
///
/// # Errors
///
/// Returns [`CoreError::Io`] on filesystem failure.
pub fn save_csv_file(records: &[ScanRecord], dir: &Path) -> CoreResult<PathBuf> {
    let filename = format!("VietSage_Scan_{}.csv", Utc::now().format("%Y%m%d_%H%M%S"));
    let path = dir.join(filename);
    let csv = build_csv_content(records);
    fs::write(&path, csv.as_bytes())?;
    Ok(path)
}

fn xlsx_err(err: rust_xlsxwriter::XlsxError) -> CoreError {
    CoreError::Excel {
        message: err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::model::{DocumentType, ScanSource, ScanStatus};
    use chrono::TimeZone;

    fn sample_records() -> Vec<ScanRecord> {
        let dt = Utc
            .with_ymd_and_hms(2025, 5, 10, 9, 30, 0)
            .single()
            .unwrap_or_else(Utc::now);
        vec![ScanRecord {
            id: Some(1),
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdQr,
            document_number: "079095001234".to_owned(),
            old_id_number: "212345678".to_owned(),
            full_name: "Nguyễn Văn An".to_owned(),
            date_of_birth: "15/05/1995".to_owned(),
            gender: "Nam".to_owned(),
            nationality: "Việt Nam".to_owned(),
            issuing_country: "VNM".to_owned(),
            address: "123 Nguyễn Huệ, Q1".to_owned(),
            issue_date: "10/01/2022".to_owned(),
            expiry_date: "15/05/2035".to_owned(),
            note: "Phòng 201, VIP".to_owned(),
            raw_data: String::new(),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: dt,
        }]
    }

    #[test]
    fn csv_has_utf8_bom_and_rfc4180_quoting() {
        let csv = build_csv_content(&sample_records());
        assert!(csv.starts_with('\u{FEFF}'));
        assert!(csv.contains("STT,Trạng thái,Loại giấy tờ"));
        assert!(csv.contains("\"Phòng 201, VIP\""));
        assert!(csv.contains("10/05/2025 09:30:00"));
    }

    #[test]
    fn excel_bytes_are_valid_zip_xlsx() -> CoreResult<()> {
        let bytes = build_excel_bytes(&sample_records())?;
        assert!(bytes.len() > 100);
        // .xlsx files are ZIP archives starting with PK\x03\x04
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        Ok(())
    }
}
