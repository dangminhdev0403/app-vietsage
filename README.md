# app-vietsage

# vietsage_khachsan_rust

Bản re-build siêu nhẹ bằng **Rust Core (UniFFI) + Kotlin Android mỏng** cho ứng dụng Android `vietsage_khachsan` (Scan & Buồng Phòng), gọi trực tiếp hệ thống Web/API sẵn có tại `https://vietsage.com` (`fullstack-vietSage`).

## Kiến trúc

```text
vietsage_khachsan_rust/
├── Cargo.toml                 # Cargo workspace + release profile tối ưu dung lượng (opt-level = "z", LTO fat, strip)
├── crates/
│   └── vietsage-core/         # Thư viện Rust cốt lõi (compile ra libvietsage_core.so cho arm64-v8a via UniFFI)
│       └── src/
│           ├── config.rs      # Base URL & HTTPS enforcement
│           ├── error.rs       # Domain error types (thiserror)
│           ├── auth/          # Unified login, rotating refresh token, session state
│           ├── scan/          # Parsers (CCCD QR, MRZ, QR Detail, VNeID OCR), SQLite, Excel, Mobile Intake API
│           ├── buongphong/    # Housekeeping tasks, Room API, QR Room Matcher, Realtime Socket.IO
│           └── update/        # GitHub Release update.json checker
└── android/                   # (Giai đoạn sau) Kotlin + Jetpack Compose + CameraX + MLKit (applicationId giữ nguyên com.example.vietsage_khachsan)
```

## Lộ trình port từ `../vietsage_khachsan` (Flutter)

1. **Giai đoạn 1 — Pure Rust Parsers & Domain Rules** (không cần mạng/UI, test 100% bằng `cargo test`):
   - `scan/parsers`: `cccd_qr_parser`, `mrz_parser`, `qr_detail_parser`, `vneid_ocr_parser`, `document_analyzer`.
   - `buongphong/rules`: `housekeeping_rules`, `qr_room_matcher`.
2. **Giai đoạn 2 — API, Storage & Realtime trong Rust**:
   - `auth` + `scan/api` (`reqwest` + `rustls`, rotating refresh token + `Idempotency-Key`).
   - `scan/db` (`rusqlite` bundled SQLite) + `scan/export` (`rust_xlsxwriter`).
   - `buongphong/api` + `buongphong/realtime` (Socket.IO / WebSocket).
   - `update` (check `update.json` từ GitHub Release).
3. **Giai đoạn 3 — UniFFI Bindings & Kotlin Android Shell**:
   - Gắn `uniffi` sinh Kotlin bindings tự động.
   - Dựng app Android `com.example.vietsage_khachsan` (`arm64-v8a`, R8 minify/shrink, CameraX + Google MLKit Barcode/OCR).
   - Cấu hình GitHub Actions build `libvietsage_core.so` + signed APK + `update.json`.

## Lệnh phát triển nhanh

```powershell
cargo test
cargo clippy --all-targets
```
