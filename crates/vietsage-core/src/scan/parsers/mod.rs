//! Document and QR code parsers for the scan module.

pub mod cccd_qr;
pub mod mrz;
pub mod qr_detail;
pub mod vneid_ocr;

pub use cccd_qr::{
    CccdQrParseResult, CccdQrStatus, RecoverRecordResult, is_likely_vneid_dynamic_qr,
    parse_cccd_qr, recover_record, sanitize_cccd_record_for_bca, validate_cccd_for_bca,
};
pub use mrz::{compute_check_digit, country_name, parse_from_ocr_text, verify_check_digit};
pub use qr_detail::{QrDetailField, QrFieldKind, QrParsedDetail, parse_qr_detail};
pub use vneid_ocr::parse_from_ocr_text as parse_vneid_ocr;
