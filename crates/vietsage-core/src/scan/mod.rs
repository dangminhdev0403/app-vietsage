//! Scan module: CCCD QR / MRZ / VNeID OCR parsers, document analysis pipeline,
//! local SQLite history, Excel/CSV export, and VietSage Mobile Intake API client.

pub mod api;
pub mod database;
pub mod document_analyzer;
pub mod export;
pub mod model;
pub mod parsers;

pub use api::{MemorySessionStore, SESSION_STORAGE_KEY, SessionStore, VietSageScanApiClient};
pub use database::{HistoryQuery, InsertScanResult, ScanDatabase};
pub use document_analyzer::{
    BarcodeFormat, DetectedBarcode, ImageAnalysisResult, OcrBoundingBox, OcrInput, OcrTextLine,
    analyze_detections, build_generic_barcode_record, decode_barcode_text,
    extract_stitched_ocr_text, format_barcode_name, looks_like_document_or_code,
};
pub use export::{
    EXPORT_HEADERS, build_csv_content, build_excel_bytes, save_csv_file, save_excel_file,
};
pub use model::{
    ActiveCheckInTarget, AuthSession, BatchItemStatus, BatchResultFilter, BatchScanItem,
    DEFAULT_DEVICE_NAME, DocumentType, HistoryDateFilter, HistoryDateMode, HistoryFilter,
    HistoryStatusFilter, HotelInfo, MobileIntakeStatus, MobilePushResult, ScanRecord, ScanSource,
    ScanStatus,
};
pub use parsers::{
    CccdQrParseResult, CccdQrStatus, QrDetailField, QrFieldKind, QrParsedDetail,
    RecoverRecordResult, compute_check_digit, country_name, is_likely_vneid_dynamic_qr,
    parse_cccd_qr, parse_from_ocr_text, parse_qr_detail, parse_vneid_ocr, recover_record,
    sanitize_cccd_record_for_bca, validate_cccd_for_bca, verify_check_digit,
};
