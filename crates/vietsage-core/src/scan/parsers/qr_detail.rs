//! Structured detail parser for generic QR / barcode payloads (VietQR/EMVCo,
//! Wi-Fi, vCard, MECARD, JSON, URL, special URIs, multiline/pipe/semicolon KV).

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Semantic category of a parsed QR detail field (used for UI icon/styling).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QrFieldKind {
    /// Identifier or barcode value.
    Code,
    /// Format or category label.
    Category,
    /// Bank name or BIN.
    Bank,
    /// Bank account or card number.
    Account,
    /// Monetary amount.
    Money,
    /// Transfer memo or note.
    Note,
    /// Person or beneficiary name.
    Person,
    /// Telephone number.
    Phone,
    /// Email address.
    Email,
    /// Organization or company.
    Organization,
    /// Physical address or city.
    Address,
    /// Web hyperlink.
    Link,
    /// Domain host name.
    Domain,
    /// Wi-Fi SSID.
    Wifi,
    /// Wi-Fi password.
    Password,
    /// Wi-Fi security mode.
    Security,
    /// Calendar date.
    Date,
    /// Geographic coordinate.
    Location,
    /// Generic informational field.
    Info,
}

/// One structured display row extracted from a generic QR / barcode payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QrDetailField {
    /// Vietnamese human-readable field label.
    pub label: String,
    /// Extracted field value.
    pub value: String,
    /// Semantic field kind.
    pub kind: QrFieldKind,
    /// Whether the UI should render the value emphasized.
    pub bold: bool,
}

/// Result of parsing a generic QR / barcode payload into structured fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QrParsedDetail {
    /// Human-readable category heading (e.g., `"VietQR • Chuyển khoản"`).
    pub category_label: String,
    /// Ordered list of extracted fields.
    pub fields: Vec<QrDetailField>,
    /// `true` when the payload matched a known structured format.
    pub is_structured: bool,
}

const VN_BANK_BINS: &[(&str, &str)] = &[
    ("970436", "Vietcombank"),
    ("970415", "VietinBank"),
    ("970418", "BIDV"),
    ("970405", "Agribank"),
    ("970407", "Techcombank"),
    ("970422", "MB Bank"),
    ("970416", "ACB"),
    ("970432", "VPBank"),
    ("970423", "TPBank"),
    ("970403", "Sacombank"),
    ("970441", "VIB"),
    ("970437", "HDBank"),
    ("970448", "OCB"),
    ("970426", "MSB"),
    ("970443", "SHB"),
    ("970431", "Eximbank"),
    ("970428", "Nam A Bank"),
    ("970449", "LPBank"),
    ("970440", "SeABank"),
    ("970412", "PVcomBank"),
    ("970429", "SCB"),
    ("970425", "ABBank"),
    ("970409", "Bac A Bank"),
    ("970427", "VietABank"),
    ("970433", "VietBank"),
    ("970454", "BVBank / Timo"),
    ("970452", "KienlongBank"),
    ("970430", "PGBank"),
    ("970419", "NCB"),
    ("970414", "OceanBank"),
    ("970438", "BaoViet Bank"),
    ("970406", "DongA Bank"),
    ("970424", "Shinhan Bank"),
    ("970457", "Woori Bank"),
    ("970458", "UOB"),
    ("970410", "Standard Chartered"),
    ("422589", "CIMB"),
    ("970439", "Public Bank"),
    ("970442", "Hong Leong Bank"),
    ("970400", "SaigonBank"),
    ("970446", "Co-opBank"),
    ("963388", "Timo"),
    ("971005", "Viettel Money"),
    ("971011", "VNPT Money"),
    ("546034", "CAKE by VPBank"),
    ("546035", "Ubank by VPBank"),
];

fn lookup_bank_bin(bin: &str) -> Option<&'static str> {
    VN_BANK_BINS
        .iter()
        .find_map(|(k, v)| (*k == bin).then_some(*v))
}

/// Parses a generic QR or barcode payload into human-readable structured fields.
#[must_use]
pub fn parse_qr_detail(raw_value: &str, format_label: &str) -> QrParsedDetail {
    let cleaned: String = raw_value
        .chars()
        .filter(|&c| !matches!(c, '\u{FEFF}' | '\u{200B}'..='\u{200D}' | '\0'))
        .collect::<String>()
        .trim()
        .to_owned();
    let trimmed_format = format_label.trim();

    if cleaned.is_empty() {
        let mut fields = Vec::new();
        if !trimmed_format.is_empty() {
            fields.push(QrDetailField {
                label: "Loại / Định dạng mã".to_owned(),
                value: trimmed_format.to_owned(),
                kind: QrFieldKind::Category,
                bold: false,
            });
        }
        return QrParsedDetail {
            category_label: if trimmed_format.is_empty() {
                "Mã vạch / QR".to_owned()
            } else {
                trimmed_format.to_owned()
            },
            fields,
            is_structured: false,
        };
    }

    if let Some(res) = try_parse_emv_qr(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_wifi(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_vcard(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_mecard(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_json(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_url(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_special_uri(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_multiline(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_pipe_delimited(&cleaned, trimmed_format) {
        return res;
    }
    if let Some(res) = try_parse_semicolon_kv(&cleaned, trimmed_format) {
        return res;
    }

    let mut fields = vec![QrDetailField {
        label: "Giá trị mã vạch / QR".to_owned(),
        value: cleaned,
        kind: QrFieldKind::Code,
        bold: true,
    }];
    if !trimmed_format.is_empty() {
        fields.push(QrDetailField {
            label: "Loại / Định dạng mã".to_owned(),
            value: trimmed_format.to_owned(),
            kind: QrFieldKind::Category,
            bold: false,
        });
    }
    QrParsedDetail {
        category_label: if trimmed_format.is_empty() {
            "Mã vạch / QR".to_owned()
        } else {
            trimmed_format.to_owned()
        },
        fields,
        is_structured: false,
    }
}

fn try_parse_emv_qr(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    if !raw.starts_with("000201") || raw.len() < 24 {
        return None;
    }
    let top = parse_tlv(raw)?;
    if top.get("00").map(String::as_str) != Some("01") {
        return None;
    }

    let mut bank_bin: Option<String> = None;
    let mut account_no: Option<String> = None;
    let mut service_code: Option<String> = None;

    let has_tag38 = top.contains_key("38");
    if let Some(tag38) = top.get("38")
        && let Some(sub38) = parse_tlv(tag38)
    {
        service_code = sub38.get("02").cloned();
        if let Some(beneficiary) = sub38.get("01") {
            if let Some(ben_tlv) = parse_tlv(beneficiary) {
                bank_bin = ben_tlv.get("00").cloned();
                account_no = ben_tlv.get("01").cloned();
            } else {
                account_no = Some(beneficiary.clone());
            }
        }
    }

    if account_no.is_none() {
        for tag in 26..=51 {
            let key = format!("{tag:02}");
            let Some(val) = top.get(&key) else {
                continue;
            };
            if let Some(sub) = parse_tlv(val)
                && let Some(sub01) = sub.get("01")
                && !sub01.is_empty()
            {
                if let Some(nested) = parse_tlv(sub01) {
                    if bank_bin.is_none() {
                        bank_bin = nested.get("00").cloned();
                    }
                    if account_no.is_none() {
                        account_no = nested.get("01").cloned();
                    }
                } else if account_no.is_none() {
                    account_no = Some(sub01.clone());
                }
                break;
            }
        }
    }

    let amount_raw = top.get("54").map_or("", |s| s.trim());
    let currency_code = top.get("53").map_or("", |s| s.trim());
    let merchant_name = top.get("59").map_or("", |s| s.trim());
    let merchant_city = top.get("60").map_or("", |s| s.trim());

    let mut transfer_note = String::new();
    let mut bill_number = String::new();
    let mut reference_label = String::new();
    if let Some(tag62) = top.get("62")
        && let Some(sub62) = parse_tlv(tag62)
    {
        transfer_note = sub62.get("08").map_or("", |s| s.trim()).to_owned();
        bill_number = sub62.get("01").map_or("", |s| s.trim()).to_owned();
        reference_label = sub62.get("05").map_or("", |s| s.trim()).to_owned();
    }

    let mut fields = Vec::new();
    if let Some(bin) = bank_bin.filter(|b| !b.is_empty()) {
        let value = match lookup_bank_bin(&bin) {
            Some(bank_name) => format!("{bank_name} (BIN {bin})"),
            None => format!("BIN {bin}"),
        };
        fields.push(QrDetailField {
            label: "Ngân hàng".to_owned(),
            value,
            kind: QrFieldKind::Bank,
            bold: true,
        });
    }
    if let Some(acc) = account_no.filter(|a| !a.is_empty()) {
        fields.push(QrDetailField {
            label: if service_code.as_deref() == Some("QRIBFTTC") {
                "Số thẻ".to_owned()
            } else {
                "Số tài khoản".to_owned()
            },
            value: acc,
            kind: QrFieldKind::Account,
            bold: true,
        });
    }
    if !merchant_name.is_empty() {
        fields.push(QrDetailField {
            label: "Đơn vị thụ hưởng".to_owned(),
            value: merchant_name.to_owned(),
            kind: QrFieldKind::Person,
            bold: fields.is_empty(),
        });
    }
    if !amount_raw.is_empty() {
        fields.push(QrDetailField {
            label: "Số tiền".to_owned(),
            value: format_currency_amount(amount_raw, currency_code),
            kind: QrFieldKind::Money,
            bold: true,
        });
    }
    if !transfer_note.is_empty() {
        fields.push(QrDetailField {
            label: "Nội dung chuyển khoản".to_owned(),
            value: transfer_note,
            kind: QrFieldKind::Note,
            bold: false,
        });
    }
    if !bill_number.is_empty() {
        fields.push(QrDetailField {
            label: "Số hóa đơn".to_owned(),
            value: bill_number,
            kind: QrFieldKind::Code,
            bold: false,
        });
    }
    if !reference_label.is_empty() {
        fields.push(QrDetailField {
            label: "Mã tham chiếu".to_owned(),
            value: reference_label,
            kind: QrFieldKind::Code,
            bold: false,
        });
    }
    if !merchant_city.is_empty() {
        fields.push(QrDetailField {
            label: "Thành phố".to_owned(),
            value: merchant_city.to_owned(),
            kind: QrFieldKind::Address,
            bold: false,
        });
    }

    if fields.is_empty() {
        return None;
    }

    if !format_label.is_empty() {
        fields.push(QrDetailField {
            label: "Loại / Định dạng mã".to_owned(),
            value: if has_tag38 {
                format!("VietQR ({format_label})")
            } else {
                format_label.to_owned()
            },
            kind: QrFieldKind::Category,
            bold: false,
        });
    }

    Some(QrParsedDetail {
        category_label: if has_tag38 {
            "VietQR • Chuyển khoản".to_owned()
        } else {
            "QR Thanh toán".to_owned()
        },
        fields,
        is_structured: true,
    })
}

fn parse_tlv(data: &str) -> Option<HashMap<String, String>> {
    let chars: Vec<char> = data.chars().collect();
    let mut result = HashMap::new();
    let mut idx = 0;
    while idx + 4 <= chars.len() {
        if !chars[idx].is_ascii_digit()
            || !chars[idx + 1].is_ascii_digit()
            || !chars[idx + 2].is_ascii_digit()
            || !chars[idx + 3].is_ascii_digit()
        {
            return None;
        }
        let tag: String = chars[idx..(idx + 2)].iter().collect();
        let len_str: String = chars[(idx + 2)..(idx + 4)].iter().collect();
        let len = len_str.parse::<usize>().ok()?;
        let value_start = idx + 4;
        let value_end = value_start + len;
        if value_end > chars.len() {
            return None;
        }
        let value: String = chars[value_start..value_end].iter().collect();
        result.insert(tag, value);
        idx = value_end;
    }
    if idx != chars.len() || result.is_empty() {
        return None;
    }
    Some(result)
}

fn format_currency_amount(raw: &str, currency_code: &str) -> String {
    let mut parts = raw.split('.');
    let int_part: String = parts
        .next()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if int_part.is_empty() {
        return raw.to_owned();
    }

    let bytes = int_part.as_bytes();
    let mut buf = String::with_capacity(bytes.len() + bytes.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        let from_right = bytes.len() - i;
        if i > 0 && from_right % 3 == 0 {
            buf.push('.');
        }
        buf.push(b as char);
    }

    let formatted = match parts.next() {
        Some(frac) if !frac.is_empty() => format!("{buf},{frac}"),
        _ => buf,
    };

    match currency_code {
        "704" => format!("{formatted} VND"),
        "840" => format!("{formatted} USD"),
        _ => formatted,
    }
}

fn try_parse_wifi(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    if raw.len() < 5 || !raw[..5].eq_ignore_ascii_case("WIFI:") {
        return None;
    }
    let body = &raw[5..];
    let segments = split_escaped(body, ';');

    let mut ssid = String::new();
    let mut password = String::new();
    let mut security = String::new();
    let mut hidden = String::new();

    for seg in segments {
        let Some(colon_idx) = seg.find(':') else {
            continue;
        };
        if colon_idx == 0 {
            continue;
        }
        let key = seg[..colon_idx].trim().to_uppercase();
        let val = unescape_qr_value(&seg[(colon_idx + 1)..]);
        match key.as_str() {
            "S" => ssid = val,
            "P" => password = val,
            "T" => security = val,
            "H" => hidden = val,
            _ => {}
        }
    }

    if ssid.is_empty() && password.is_empty() {
        return None;
    }

    let mut fields = Vec::new();
    if !ssid.is_empty() {
        fields.push(QrDetailField {
            label: "Tên mạng (SSID)".to_owned(),
            value: ssid,
            kind: QrFieldKind::Wifi,
            bold: true,
        });
    }
    if !password.is_empty() {
        fields.push(QrDetailField {
            label: "Mật khẩu".to_owned(),
            value: password,
            kind: QrFieldKind::Password,
            bold: true,
        });
    }
    if !security.is_empty() {
        fields.push(QrDetailField {
            label: "Bảo mật".to_owned(),
            value: if security == "nopass" {
                "Không mật khẩu".to_owned()
            } else {
                security
            },
            kind: QrFieldKind::Security,
            bold: false,
        });
    }
    if hidden.eq_ignore_ascii_case("true") {
        fields.push(QrDetailField {
            label: "Mạng ẩn".to_owned(),
            value: "Có".to_owned(),
            kind: QrFieldKind::Info,
            bold: false,
        });
    }
    append_format_label(&mut fields, format_label);

    Some(QrParsedDetail {
        category_label: "QR Wi-Fi".to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_vcard(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    if !raw.to_uppercase().contains("BEGIN:VCARD") {
        return None;
    }
    let mut fields = Vec::new();
    let mut fallback_name = String::new();

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let upper = trimmed.to_uppercase();
        if upper == "BEGIN:VCARD" || upper == "END:VCARD" || upper.starts_with("VERSION:") {
            continue;
        }
        let Some(colon_idx) = trimmed.find(':') else {
            continue;
        };
        if colon_idx == 0 {
            continue;
        }
        let key_part = trimmed[..colon_idx].to_uppercase();
        let base_key = key_part.split(';').next().unwrap_or("").trim();
        let val = trimmed[(colon_idx + 1)..].trim();
        if val.is_empty() {
            continue;
        }

        match base_key {
            "FN" => fields.push(QrDetailField {
                label: "Họ và tên".to_owned(),
                value: val.to_owned(),
                kind: QrFieldKind::Person,
                bold: true,
            }),
            "N" => {
                fallback_name = val
                    .split(';')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            "TEL" => fields.push(QrDetailField {
                label: "Số điện thoại".to_owned(),
                value: val.to_owned(),
                kind: QrFieldKind::Phone,
                bold: true,
            }),
            "EMAIL" => fields.push(QrDetailField {
                label: "Email".to_owned(),
                value: val.to_owned(),
                kind: QrFieldKind::Email,
                bold: false,
            }),
            "ORG" => fields.push(QrDetailField {
                label: "Tổ chức / Công ty".to_owned(),
                value: val.replace(';', " • "),
                kind: QrFieldKind::Organization,
                bold: false,
            }),
            "TITLE" => fields.push(QrDetailField {
                label: "Chức vụ".to_owned(),
                value: val.to_owned(),
                kind: QrFieldKind::Info,
                bold: false,
            }),
            "ADR" => {
                let addr = val
                    .split(';')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ");
                if !addr.is_empty() {
                    fields.push(QrDetailField {
                        label: "Địa chỉ".to_owned(),
                        value: addr,
                        kind: QrFieldKind::Address,
                        bold: false,
                    });
                }
            }
            "URL" => fields.push(QrDetailField {
                label: "Website".to_owned(),
                value: val.to_owned(),
                kind: QrFieldKind::Link,
                bold: false,
            }),
            "NOTE" => fields.push(QrDetailField {
                label: "Ghi chú".to_owned(),
                value: val.to_owned(),
                kind: QrFieldKind::Note,
                bold: false,
            }),
            _ => {}
        }
    }

    if !fallback_name.is_empty() && !fields.iter().any(|f| f.label == "Họ và tên") {
        fields.insert(
            0,
            QrDetailField {
                label: "Họ và tên".to_owned(),
                value: fallback_name,
                kind: QrFieldKind::Person,
                bold: true,
            },
        );
    }

    if fields.is_empty() {
        return None;
    }
    append_format_label(&mut fields, format_label);

    Some(QrParsedDetail {
        category_label: "QR Danh bạ (vCard)".to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_mecard(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    if raw.len() < 7 || !raw[..7].eq_ignore_ascii_case("MECARD:") {
        return None;
    }
    let body = &raw[7..];
    let segments = split_escaped(body, ';');
    let mut fields = Vec::new();

    for seg in segments {
        let Some(colon_idx) = seg.find(':') else {
            continue;
        };
        if colon_idx == 0 {
            continue;
        }
        let key = seg[..colon_idx].trim().to_uppercase();
        let val = unescape_qr_value(&seg[(colon_idx + 1)..]).trim().to_owned();
        if val.is_empty() {
            continue;
        }
        match key.as_str() {
            "N" => fields.push(QrDetailField {
                label: "Họ và tên".to_owned(),
                value: val
                    .replace(',', " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
                kind: QrFieldKind::Person,
                bold: true,
            }),
            "TEL" => fields.push(QrDetailField {
                label: "Số điện thoại".to_owned(),
                value: val,
                kind: QrFieldKind::Phone,
                bold: true,
            }),
            "EMAIL" => fields.push(QrDetailField {
                label: "Email".to_owned(),
                value: val,
                kind: QrFieldKind::Email,
                bold: false,
            }),
            "ADR" => fields.push(QrDetailField {
                label: "Địa chỉ".to_owned(),
                value: val,
                kind: QrFieldKind::Address,
                bold: false,
            }),
            "URL" => fields.push(QrDetailField {
                label: "Website".to_owned(),
                value: val,
                kind: QrFieldKind::Link,
                bold: false,
            }),
            "ORG" => fields.push(QrDetailField {
                label: "Tổ chức".to_owned(),
                value: val,
                kind: QrFieldKind::Organization,
                bold: false,
            }),
            "NOTE" => fields.push(QrDetailField {
                label: "Ghi chú".to_owned(),
                value: val,
                kind: QrFieldKind::Note,
                bold: false,
            }),
            _ => {}
        }
    }

    if fields.is_empty() {
        return None;
    }
    append_format_label(&mut fields, format_label);

    Some(QrParsedDetail {
        category_label: "QR Danh bạ (MECARD)".to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_json(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    if !raw.starts_with('{') || !raw.ends_with('}') {
        return None;
    }
    let decoded: Value = serde_json::from_str(raw).ok()?;
    let obj = decoded.as_object()?;
    let mut fields = Vec::new();
    visit_json_object(obj, "", &mut fields);

    if fields.is_empty() {
        return None;
    }
    append_format_label(&mut fields, format_label);

    Some(QrParsedDetail {
        category_label: "QR Dữ liệu JSON".to_owned(),
        fields,
        is_structured: true,
    })
}

fn visit_json_object(
    map: &serde_json::Map<String, Value>,
    prefix: &str,
    fields: &mut Vec<QrDetailField>,
) {
    for (raw_key, val) in map {
        let key = raw_key.trim();
        if key.is_empty() || val.is_null() {
            continue;
        }
        let full_key = if prefix.is_empty() {
            key.to_owned()
        } else {
            format!("{prefix}.{key}")
        };
        match val {
            Value::Object(nested) => visit_json_object(nested, &full_key, fields),
            Value::Array(arr) => {
                let joined = arr
                    .iter()
                    .filter_map(|item| match item {
                        Value::Null => None,
                        Value::String(s) => {
                            let t = s.trim();
                            (!t.is_empty()).then(|| t.to_owned())
                        }
                        other => {
                            let s = other.to_string();
                            let t = s.trim();
                            (!t.is_empty()).then(|| t.to_owned())
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                if !joined.is_empty() {
                    let bold = fields.is_empty();
                    fields.push(QrDetailField {
                        label: humanize_key(&full_key),
                        kind: infer_kind(key, &joined),
                        value: joined,
                        bold,
                    });
                }
            }
            Value::String(s) => {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    let bold = fields.is_empty();
                    fields.push(QrDetailField {
                        label: humanize_key(&full_key),
                        kind: infer_kind(key, trimmed),
                        value: trimmed.to_owned(),
                        bold,
                    });
                }
            }
            other => {
                let s = other.to_string();
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    let bold = fields.is_empty();
                    fields.push(QrDetailField {
                        label: humanize_key(&full_key),
                        kind: infer_kind(key, trimmed),
                        value: trimmed.to_owned(),
                        bold,
                    });
                }
            }
        }
    }
}

fn try_parse_url(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    let lower = raw.to_lowercase();
    if !lower.starts_with("http://") && !lower.starts_with("https://") {
        return None;
    }
    if raw.contains('\n') || raw.contains(' ') {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    let host = url.host_str()?;
    if host.is_empty() {
        return None;
    }

    let mut fields = vec![
        QrDetailField {
            label: "Liên kết (URL)".to_owned(),
            value: raw.to_owned(),
            kind: QrFieldKind::Link,
            bold: true,
        },
        QrDetailField {
            label: "Tên miền".to_owned(),
            value: host.to_owned(),
            kind: QrFieldKind::Domain,
            bold: false,
        },
    ];

    if !url.path().is_empty() && url.path() != "/" {
        fields.push(QrDetailField {
            label: "Đường dẫn".to_owned(),
            value: url.path().to_owned(),
            kind: QrFieldKind::Info,
            bold: false,
        });
    }

    for (k, v) in url.query_pairs() {
        let kt = k.trim();
        let vt = v.trim();
        if kt.is_empty() || vt.is_empty() {
            continue;
        }
        fields.push(QrDetailField {
            label: humanize_key(kt),
            kind: infer_kind(kt, vt),
            value: vt.to_owned(),
            bold: false,
        });
    }

    append_format_label(&mut fields, format_label);
    Some(QrParsedDetail {
        category_label: "QR Liên kết Web".to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_special_uri(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    let lower = raw.to_lowercase();
    let mut fields = Vec::new();
    let mut category: Option<&'static str> = None;

    if lower.starts_with("mailto:") {
        let parsed = Url::parse(raw).ok();
        let email = parsed
            .as_ref()
            .map(|u| u.path().trim().to_owned())
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| raw[7..].split('?').next().unwrap_or("").trim().to_owned());
        if !email.is_empty() {
            category = Some("QR Email");
            fields.push(QrDetailField {
                label: "Email".to_owned(),
                value: email,
                kind: QrFieldKind::Email,
                bold: true,
            });
            if let Some(url) = parsed {
                for (k, v) in url.query_pairs() {
                    let vt = v.trim();
                    if vt.is_empty() {
                        continue;
                    }
                    if k.eq_ignore_ascii_case("subject") {
                        fields.push(QrDetailField {
                            label: "Tiêu đề".to_owned(),
                            value: vt.to_owned(),
                            kind: QrFieldKind::Info,
                            bold: false,
                        });
                    } else if k.eq_ignore_ascii_case("body") {
                        fields.push(QrDetailField {
                            label: "Nội dung".to_owned(),
                            value: vt.to_owned(),
                            kind: QrFieldKind::Note,
                            bold: false,
                        });
                    }
                }
            }
        }
    } else if lower.starts_with("tel:") {
        let phone = raw[4..].trim();
        if !phone.is_empty() {
            category = Some("QR Điện thoại");
            fields.push(QrDetailField {
                label: "Số điện thoại".to_owned(),
                value: phone.to_owned(),
                kind: QrFieldKind::Phone,
                bold: true,
            });
        }
    } else if lower.starts_with("smsto:") || lower.starts_with("sms:") {
        if let Some(colon) = raw.find(':') {
            let rest = &raw[(colon + 1)..];
            let mut split = rest.splitn(2, ':');
            let phone = split.next().unwrap_or("").trim();
            let msg = split.next().unwrap_or("").trim();
            if !phone.is_empty() {
                category = Some("QR Tin nhắn SMS");
                fields.push(QrDetailField {
                    label: "Số điện thoại".to_owned(),
                    value: phone.to_owned(),
                    kind: QrFieldKind::Phone,
                    bold: true,
                });
                if !msg.is_empty() {
                    fields.push(QrDetailField {
                        label: "Nội dung tin nhắn".to_owned(),
                        value: msg.to_owned(),
                        kind: QrFieldKind::Note,
                        bold: false,
                    });
                }
            }
        }
    } else if lower.starts_with("geo:") {
        let coords: Vec<&str> = raw[4..]
            .split('?')
            .next()
            .unwrap_or("")
            .split(',')
            .collect();
        if coords.len() >= 2 {
            category = Some("QR Tọa độ");
            fields.push(QrDetailField {
                label: "Vĩ độ (Latitude)".to_owned(),
                value: coords[0].trim().to_owned(),
                kind: QrFieldKind::Location,
                bold: true,
            });
            fields.push(QrDetailField {
                label: "Kinh độ (Longitude)".to_owned(),
                value: coords[1].trim().to_owned(),
                kind: QrFieldKind::Location,
                bold: true,
            });
        }
    }

    let cat = category?;
    if fields.is_empty() {
        return None;
    }
    append_format_label(&mut fields, format_label);
    Some(QrParsedDetail {
        category_label: cat.to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_multiline(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return None;
    }
    let mut fields = Vec::with_capacity(lines.len() + 1);
    for line in lines {
        let (k, v) = split_key_value(line)?;
        let bold = fields.is_empty();
        fields.push(QrDetailField {
            label: humanize_key(k),
            kind: infer_kind(k, v),
            value: v.to_owned(),
            bold,
        });
    }
    append_format_label(&mut fields, format_label);
    Some(QrParsedDetail {
        category_label: "Thông tin mã QR".to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_pipe_delimited(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    let normalized = raw.replace(['｜', '¦'], "|");
    if !normalized.contains('|') {
        return None;
    }
    let parts: Vec<&str> = normalized
        .split('|')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let mut fields = Vec::with_capacity(parts.len() + 1);
    for part in parts {
        let (k, v) = split_key_value(part)?;
        let bold = fields.is_empty();
        fields.push(QrDetailField {
            label: humanize_key(k),
            kind: infer_kind(k, v),
            value: v.to_owned(),
            bold,
        });
    }
    append_format_label(&mut fields, format_label);
    Some(QrParsedDetail {
        category_label: "Thông tin mã QR".to_owned(),
        fields,
        is_structured: true,
    })
}

fn try_parse_semicolon_kv(raw: &str, format_label: &str) -> Option<QrParsedDetail> {
    if !raw.contains(';') {
        return None;
    }
    let parts: Vec<&str> = raw
        .split(';')
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() < 2 {
        return None;
    }
    let mut pairs = Vec::with_capacity(parts.len());
    for part in parts {
        pairs.push(split_key_value(part)?);
    }
    let mut fields: Vec<QrDetailField> = pairs
        .into_iter()
        .enumerate()
        .map(|(i, (k, v))| QrDetailField {
            label: humanize_key(k),
            kind: infer_kind(k, v),
            value: v.to_owned(),
            bold: i == 0,
        })
        .collect();
    append_format_label(&mut fields, format_label);
    Some(QrParsedDetail {
        category_label: "Thông tin mã QR".to_owned(),
        fields,
        is_structured: true,
    })
}

fn split_key_value(segment: &str) -> Option<(&str, &str)> {
    let trimmed = segment.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        return None;
    }

    let colon_idx = trimmed.find(':');
    let eq_idx = trimmed.find('=');
    let sep_idx = match (colon_idx, eq_idx) {
        (Some(c), Some(e)) if c > 0 && c < e => c,
        (Some(c), None) if c > 0 => c,
        (_, Some(e)) if e > 0 => e,
        _ => return None,
    };

    let key = trimmed[..sep_idx].trim();
    if key.chars().count() > 40 {
        return None;
    }
    let val = trimmed[(sep_idx + 1)..].trim();
    if key.is_empty() || val.is_empty() {
        return None;
    }
    if key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((key, val))
}

fn split_escaped(input: &str, delimiter: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut escaped = false;
    for ch in input.chars() {
        if escaped {
            buf.push('\\');
            buf.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == delimiter {
            if !buf.is_empty() {
                parts.push(std::mem::take(&mut buf));
            }
        } else {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        parts.push(buf);
    }
    parts
}

fn unescape_qr_value(value: &str) -> String {
    value
        .replace(r"\;", ";")
        .replace(r"\:", ":")
        .replace(r"\,", ",")
        .replace(r#"\""#, "\"")
        .replace(r"\\", r"\")
}

fn append_format_label(fields: &mut Vec<QrDetailField>, format_label: &str) {
    if !format_label.is_empty() {
        fields.push(QrDetailField {
            label: "Loại / Định dạng mã".to_owned(),
            value: format_label.to_owned(),
            kind: QrFieldKind::Category,
            bold: false,
        });
    }
}

fn humanize_key(raw_key: &str) -> String {
    let normalized: String = raw_key
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '_' | '-' | '.'))
        .collect();
    match normalized.as_str() {
        "name" | "fullname" | "displayname" | "hoten" | "hovaten" => "Họ và tên".to_owned(),
        "cccd" | "cmnd" | "idnumber" | "identitynumber" | "socccd" | "sogiayto" => {
            "Số giấy tờ".to_owned()
        }
        "dob" | "dateofbirth" | "birthday" | "ngaysinh" => "Ngày sinh".to_owned(),
        "gender" | "sex" | "gioitinh" => "Giới tính".to_owned(),
        "phone" | "tel" | "mobile" | "sdt" | "sodienthoai" => "Số điện thoại".to_owned(),
        "email" | "mail" => "Email".to_owned(),
        "address" | "diachi" | "residence" | "noithuongtru" => "Địa chỉ".to_owned(),
        "amount" | "total" | "sotien" => "Số tiền".to_owned(),
        "note" | "ghichu" | "memo" | "description" | "noidung" => "Ghi chú".to_owned(),
        "room" | "phong" | "sophong" => "Số phòng".to_owned(),
        "code" | "bookingcode" | "reservation" | "ma" => "Mã".to_owned(),
        "bank" | "nganhang" => "Ngân hàng".to_owned(),
        "account" | "stk" | "sotaikhoan" => "Số tài khoản".to_owned(),
        "url" | "link" | "website" => "Liên kết".to_owned(),
        _ => {
            let trimmed = raw_key.trim();
            let mut chars = trimmed.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => "Thông tin".to_owned(),
            }
        }
    }
}

fn infer_kind(key: &str, value: &str) -> QrFieldKind {
    let k = key.to_lowercase();
    let v = value.to_lowercase();
    if v.starts_with("http://") || v.starts_with("https://") {
        return QrFieldKind::Link;
    }
    if k.contains("email")
        || k.contains("mail")
        || email_regex().is_some_and(|re| re.is_match(value))
    {
        return QrFieldKind::Email;
    }
    if k.contains("phone") || k.contains("tel") || k.contains("sdt") || k.contains("mobile") {
        return QrFieldKind::Phone;
    }
    if k.contains("name") || k.contains("ten") {
        return QrFieldKind::Person;
    }
    if k.contains("date")
        || k.contains("dob")
        || k.contains("ngay")
        || dmy_regex().is_some_and(|re| re.is_match(value))
    {
        return QrFieldKind::Date;
    }
    if k.contains("amount") || k.contains("tien") || k.contains("price") {
        return QrFieldKind::Money;
    }
    if k.contains("bank") || k.contains("nganhang") {
        return QrFieldKind::Bank;
    }
    if k.contains("account") || k.contains("stk") {
        return QrFieldKind::Account;
    }
    if k.contains("addr") || k.contains("diachi") {
        return QrFieldKind::Address;
    }
    if k.contains("note") || k.contains("ghichu") || k.contains("noidung") {
        return QrFieldKind::Note;
    }
    if k.contains("id") || k.contains("cccd") || k.contains("code") || k.contains("ma") {
        return QrFieldKind::Code;
    }
    QrFieldKind::Info
}

fn email_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^[^@\s]+@[^@\s]+\.[^@\s]+$").ok())
        .as_ref()
}

fn dmy_regex() -> Option<&'static Regex> {
    static RE: OnceLock<Option<Regex>> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^\d{1,2}[/\-.]\d{1,2}[/\-.]\d{4}$").ok())
        .as_ref()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tlv(tag: &str, value: &str) -> String {
        format!("{tag}{:02}{value}", value.chars().count())
    }

    #[test]
    fn parses_vietqr_emvco_payload() {
        let ben = format!("{}{}", tlv("00", "970436"), tlv("01", "0123456789"));
        let tag38 = format!("{}{}{}", tlv("00", "A000000727"), tlv("01", &ben), tlv("02", "QRIBFTTA"));
        let tag62 = tlv("08", "Dat coc phong 201");
        let payload = format!(
            "{}{}{}{}{}{}",
            tlv("00", "01"),
            tlv("38", &tag38),
            tlv("53", "704"),
            tlv("54", "1500000"),
            tlv("62", &tag62),
            tlv("63", "ABCD")
        );

        let parsed = parse_qr_detail(&payload, "QR Code");
        assert!(parsed.is_structured);
        assert_eq!(parsed.category_label, "VietQR • Chuyển khoản");
        assert!(parsed.fields.iter().any(|f| f.label == "Ngân hàng" && f.value == "Vietcombank (BIN 970436)"));
        assert!(parsed.fields.iter().any(|f| f.label == "Số tài khoản" && f.value == "0123456789"));
        assert!(parsed.fields.iter().any(|f| f.label == "Số tiền" && f.value == "1.500.000 VND"));
        assert!(parsed.fields.iter().any(|f| f.label == "Nội dung chuyển khoản" && f.value == "Dat coc phong 201"));
    }

    #[test]
    fn parses_wifi_qr_with_escaped_semicolon() {
        let parsed = parse_qr_detail(r"WIFI:T:WPA;S:VietSage\;Guest;P:pass\:123;H:true;;", "QR Code");
        assert!(parsed.is_structured);
        assert_eq!(parsed.category_label, "QR Wi-Fi");
        assert!(parsed.fields.iter().any(|f| f.label == "Tên mạng (SSID)" && f.value == "VietSage;Guest"));
        assert!(parsed.fields.iter().any(|f| f.label == "Mật khẩu" && f.value == "pass:123"));
        assert!(parsed.fields.iter().any(|f| f.label == "Mạng ẩn" && f.value == "Có"));
    }

    #[test]
    fn parses_url_and_vcard_and_fallback() {
        let url_parsed = parse_qr_detail("https://vietsage.com/checkin?room=302&name=An", "QR Code");
        assert!(url_parsed.is_structured);
        assert_eq!(url_parsed.category_label, "QR Liên kết Web");
        assert!(url_parsed.fields.iter().any(|f| f.label == "Số phòng" && f.value == "302"));

        let vcard = "BEGIN:VCARD\nVERSION:3.0\nFN:Nguyễn Văn A\nTEL:0909123456\nEND:VCARD";
        let vc_parsed = parse_qr_detail(vcard, "");
        assert!(vc_parsed.is_structured);
        assert_eq!(vc_parsed.category_label, "QR Danh bạ (vCard)");

        let plain = parse_qr_detail("8934567890123", "Mã vạch EAN-13");
        assert!(!plain.is_structured);
        assert_eq!(plain.category_label, "Mã vạch EAN-13");
    }
}
