//! Local SQLite persistence for scanned document history using `rusqlite`.
//!
//! Supports both on-disk files (Android app storage) and `:memory:` databases
//! (unit/integration tests), with schema v1->v2 migration, startup barcode
//! recovery, and same-day deduplication.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Datelike, Duration, NaiveDateTime, TimeZone, Utc};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};

use crate::error::{CoreError, CoreResult};
use crate::scan::model::{DocumentType, ScanRecord, ScanSource, ScanStatus};
use crate::scan::parsers::cccd_qr;

const TABLE_NAME: &str = "scan_records";

/// Result returned when persisting a scanned document with daily deduplication.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsertScanResult {
    /// Persisted record (or the existing same-day record when deduplicated).
    pub record: ScanRecord,
    /// `true` when the same document was already scanned successfully on that calendar day.
    pub is_duplicate_today: bool,
}

/// Query filter options for [`ScanDatabase::get_all`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HistoryQuery {
    /// Free-text search matched against name, document number, old ID, address, note, and status message.
    pub query: String,
    /// Optional document type filter.
    pub document_type: Option<DocumentType>,
    /// Optional scan status filter.
    pub scan_status: Option<ScanStatus>,
    /// Inclusive lower bound on `scanned_at`.
    pub from_date: Option<DateTime<Utc>>,
    /// Exclusive upper bound on `scanned_at`.
    pub to_date_exclusive: Option<DateTime<Utc>>,
}

/// Thread-safe SQLite database handle for local scan history.
#[derive(Debug)]
pub struct ScanDatabase {
    conn: Mutex<Connection>,
}

impl ScanDatabase {
    /// Opens (or creates) a SQLite scan history database at `path` and runs
    /// schema initialization, column migrations, and startup maintenance.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] if SQLite cannot open or migrate the file.
    pub fn open(path: impl AsRef<Path>) -> CoreResult<Self> {
        let conn = Connection::open(path)?;
        Self::from_connection(conn)
    }

    /// Opens an in-memory SQLite scan history database (`:memory:`), ideal for tests.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] if SQLite initialization fails.
    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::from_connection(conn)
    }

    fn from_connection(mut conn: Connection) -> CoreResult<Self> {
        initialize_schema(&conn)?;
        recover_structured_barcode_records(&mut conn)?;
        deduplicate_existing_daily_records(&mut conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    fn lock_conn(&self) -> CoreResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn.lock().map_err(|_| CoreError::InvalidInput {
            reason: "scan database mutex poisoned".to_owned(),
        })
    }

    /// Pure helper selecting which record IDs are redundant same-day duplicates.
    /// Only deduplicates [`ScanStatus::Success`] records so logged `duplicate`
    /// and `failed` history events are always preserved.
    #[must_use]
    pub fn find_redundant_daily_duplicate_ids(records: &[ScanRecord]) -> Vec<i64> {
        let mut groups: HashMap<String, Vec<&ScanRecord>> = HashMap::new();
        for r in records {
            if r.id.is_none() || r.scan_status != ScanStatus::Success {
                continue;
            }
            let d = r.scanned_at;
            let day_key = format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day());
            let group_key = format!("{day_key}|{}", Self::normalized_identity_key(r));
            groups.entry(group_key).or_default().push(r);
        }

        let mut to_delete = Vec::new();
        for mut group in groups.into_values() {
            if group.len() <= 1 {
                continue;
            }
            group.sort_by(|a, b| {
                let a_has_note = u8::from(!a.note.trim().is_empty());
                let b_has_note = u8::from(!b.note.trim().is_empty());
                b_has_note
                    .cmp(&a_has_note)
                    .then_with(|| {
                        let a_has_name = u8::from(!a.full_name.trim().is_empty());
                        let b_has_name = u8::from(!b.full_name.trim().is_empty());
                        b_has_name.cmp(&a_has_name)
                    })
                    .then_with(|| a.scanned_at.cmp(&b.scanned_at))
                    .then_with(|| a.id.unwrap_or(0).cmp(&b.id.unwrap_or(0)))
            });
            for redundant in group.into_iter().skip(1) {
                if let Some(id) = redundant.id {
                    to_delete.push(id);
                }
            }
        }
        to_delete
    }

    /// Returns the UTC calendar-day bounds `[start_of_day, next_day)` for `dt`.
    #[must_use]
    pub fn day_bounds_for(dt: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
        let start = Utc
            .with_ymd_and_hms(dt.year(), dt.month(), dt.day(), 0, 0, 0)
            .single()
            .unwrap_or(dt);
        (start, start + Duration::days(1))
    }

    /// Normalized identity key for deduplicating scans of the same document.
    #[must_use]
    pub fn normalized_identity_key(record: &ScanRecord) -> String {
        let doc_num = record.document_number.trim().to_uppercase();
        if !doc_num.is_empty() {
            format!("doc:{doc_num}")
        } else {
            format!(
                "{}:raw:{}",
                record.document_type.code(),
                record.raw_data.trim()
            )
        }
    }

    /// Checks whether the exact same document has already been scanned successfully
    /// on the same calendar day as `record.scanned_at`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite query failure.
    pub fn find_duplicate_on_day(&self, record: &ScanRecord) -> CoreResult<Option<ScanRecord>> {
        let conn = self.lock_conn()?;
        find_duplicate_on_day_inner(&conn, record)
    }

    /// Inserts a non-deduplicated history event (used to log [`ScanStatus::Failed`]
    /// and [`ScanStatus::Duplicate`] attempts).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite insert failure.
    pub fn insert_status_log(&self, record: &ScanRecord) -> CoreResult<ScanRecord> {
        let conn = self.lock_conn()?;
        let id = insert_row(&conn, record)?;
        let mut inserted = record.clone();
        inserted.id = Some(id);
        Ok(inserted)
    }

    /// Inserts `record` only if the same document has NOT already been scanned
    /// successfully on that calendar day.
    ///
    /// If a duplicate exists today, returns the existing successful record with
    /// `is_duplicate_today: true`. When `log_duplicate_attempt` is `true`, also
    /// inserts a [`ScanStatus::Duplicate`] audit log row.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite query/insert failure.
    pub fn insert_if_not_duplicate_today(
        &self,
        record: &ScanRecord,
        log_duplicate_attempt: bool,
        duplicate_reason: &str,
        duplicate_image_path: &str,
    ) -> CoreResult<InsertScanResult> {
        let conn = self.lock_conn()?;
        if let Some(existing) = find_duplicate_on_day_inner(&conn, record)? {
            if log_duplicate_attempt {
                let mut dup_log = record.clone();
                dup_log.id = None;
                dup_log.scan_status = ScanStatus::Duplicate;
                dup_log.status_message = if duplicate_reason.is_empty() {
                    "Đã quét trùng trong ngày".to_owned()
                } else {
                    duplicate_reason.to_owned()
                };
                if !duplicate_image_path.is_empty() {
                    dup_log.image_path = duplicate_image_path.to_owned();
                }
                let _ = insert_row(&conn, &dup_log)?;
            }
            return Ok(InsertScanResult {
                record: existing,
                is_duplicate_today: true,
            });
        }

        let mut to_insert = record.clone();
        to_insert.id = None;
        to_insert.scan_status = ScanStatus::Success;
        let id = insert_row(&conn, &to_insert)?;
        to_insert.id = Some(id);
        Ok(InsertScanResult {
            record: to_insert,
            is_duplicate_today: false,
        })
    }

    /// Convenience wrapper around [`Self::insert_if_not_duplicate_today`] without duplicate logging.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite failure.
    pub fn insert(&self, record: &ScanRecord) -> CoreResult<ScanRecord> {
        Ok(self
            .insert_if_not_duplicate_today(record, false, "Đã quét trùng trong ngày", "")?
            .record)
    }

    /// Updates an existing persisted record by its `id`. No-op if `record.id` is `None`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite update failure.
    pub fn update(&self, record: &ScanRecord) -> CoreResult<()> {
        let Some(id) = record.id else {
            return Ok(());
        };
        let conn = self.lock_conn()?;
        update_row(&conn, id, record)?;
        Ok(())
    }

    /// Deletes a single scan record by primary key `id`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite delete failure.
    pub fn delete(&self, id: i64) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(&format!("DELETE FROM {TABLE_NAME} WHERE id = ?1"), params![id])?;
        Ok(())
    }

    /// Deletes all rows in `scan_records`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite delete failure.
    pub fn delete_all(&self) -> CoreResult<()> {
        let conn = self.lock_conn()?;
        conn.execute(&format!("DELETE FROM {TABLE_NAME}"), [])?;
        Ok(())
    }

    /// Queries scan history ordered by `scanned_at DESC` using [`HistoryQuery`].
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite query failure.
    pub fn get_all(&self, filter: &HistoryQuery) -> CoreResult<Vec<ScanRecord>> {
        let conn = self.lock_conn()?;
        let mut clauses: Vec<String> = Vec::new();
        let mut args: Vec<SqlValue> = Vec::new();

        if let Some(doc_type) = filter.document_type {
            clauses.push("document_type = ?".to_owned());
            args.push(SqlValue::Text(doc_type.code().to_owned()));
        }
        if let Some(status) = filter.scan_status {
            clauses.push("scan_status = ?".to_owned());
            args.push(SqlValue::Text(status.code().to_owned()));
        }
        if let Some(from) = filter.from_date {
            clauses.push("scanned_at >= ?".to_owned());
            args.push(SqlValue::Text(format_db_timestamp(from)));
        }
        if let Some(to) = filter.to_date_exclusive {
            clauses.push("scanned_at < ?".to_owned());
            args.push(SqlValue::Text(format_db_timestamp(to)));
        }
        let trimmed = filter.query.trim();
        if !trimmed.is_empty() {
            clauses.push(
                "(full_name LIKE ? OR document_number LIKE ? OR old_id_number LIKE ? OR address LIKE ? OR note LIKE ? OR status_message LIKE ?)".to_owned(),
            );
            let pattern = format!("%{trimmed}%");
            for _ in 0..6 {
                args.push(SqlValue::Text(pattern.clone()));
            }
        }

        let mut sql = format!("SELECT {SELECT_COLUMNS} FROM {TABLE_NAME}");
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        sql.push_str(" ORDER BY scanned_at DESC");

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(args.iter()), row_to_record)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    /// Returns the total number of rows in `scan_records`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite query failure.
    pub fn get_total_count(&self) -> CoreResult<i64> {
        let conn = self.lock_conn()?;
        let count: i64 =
            conn.query_row(&format!("SELECT COUNT(*) FROM {TABLE_NAME}"), [], |row| {
                row.get(0)
            })?;
        Ok(count)
    }

    /// Returns the most recent `limit` scan records ordered by `scanned_at DESC`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Database`] on SQLite query failure.
    pub fn get_recent(&self, limit: usize) -> CoreResult<Vec<ScanRecord>> {
        let conn = self.lock_conn()?;
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM {TABLE_NAME} ORDER BY scanned_at DESC LIMIT ?1"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params![limit as i64], row_to_record)?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }
}

const SELECT_COLUMNS: &str = "id, document_type, scan_source, document_number, old_id_number, \
    full_name, date_of_birth, gender, nationality, issuing_country, address, issue_date, \
    expiry_date, note, raw_data, scan_status, status_message, image_path, scanned_at";

fn initialize_schema(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(&format!(
        "
        CREATE TABLE IF NOT EXISTS {TABLE_NAME} (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            document_type TEXT NOT NULL,
            scan_source TEXT NOT NULL,
            document_number TEXT NOT NULL,
            old_id_number TEXT NOT NULL DEFAULT '',
            full_name TEXT NOT NULL,
            date_of_birth TEXT NOT NULL DEFAULT '',
            gender TEXT NOT NULL DEFAULT '',
            nationality TEXT NOT NULL DEFAULT '',
            issuing_country TEXT NOT NULL DEFAULT '',
            address TEXT NOT NULL DEFAULT '',
            issue_date TEXT NOT NULL DEFAULT '',
            expiry_date TEXT NOT NULL DEFAULT '',
            note TEXT NOT NULL DEFAULT '',
            raw_data TEXT NOT NULL DEFAULT '',
            scan_status TEXT NOT NULL DEFAULT 'success',
            status_message TEXT NOT NULL DEFAULT '',
            image_path TEXT NOT NULL DEFAULT '',
            scanned_at TEXT NOT NULL,
            sync_status TEXT NOT NULL DEFAULT 'pending',
            synced_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_scan_records_scanned_at ON {TABLE_NAME}(scanned_at DESC);
        CREATE INDEX IF NOT EXISTS idx_scan_records_doc_num ON {TABLE_NAME}(document_number);
        "
    ))?;

    // v1 -> v2 column migration for databases created by older Flutter releases.
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({TABLE_NAME})"))?;
    let existing_cols: HashSet<String> = stmt
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .collect();

    if !existing_cols.contains("scan_status") {
        conn.execute(
            &format!("ALTER TABLE {TABLE_NAME} ADD COLUMN scan_status TEXT NOT NULL DEFAULT 'success'"),
            [],
        )?;
    }
    if !existing_cols.contains("status_message") {
        conn.execute(
            &format!("ALTER TABLE {TABLE_NAME} ADD COLUMN status_message TEXT NOT NULL DEFAULT ''"),
            [],
        )?;
    }
    if !existing_cols.contains("image_path") {
        conn.execute(
            &format!("ALTER TABLE {TABLE_NAME} ADD COLUMN image_path TEXT NOT NULL DEFAULT ''"),
            [],
        )?;
    }
    conn.execute(
        &format!("CREATE INDEX IF NOT EXISTS idx_scan_records_status ON {TABLE_NAME}(scan_status)"),
        [],
    )?;
    Ok(())
}

fn recover_structured_barcode_records(conn: &mut Connection) -> CoreResult<()> {
    let candidates: Vec<ScanRecord> = {
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_COLUMNS} FROM {TABLE_NAME} WHERE document_type = ?1 AND scan_status != ?2"
        ))?;
        let rows = stmt.query_map(
            params![DocumentType::Barcode.code(), ScanStatus::Failed.code()],
            row_to_record,
        )?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        list
    };

    let updates: Vec<ScanRecord> = candidates
        .into_iter()
        .filter(|r| r.id.is_some())
        .filter_map(|existing| {
            let recovered = cccd_qr::recover_record(existing);
            recovered.changed.then_some(recovered.record)
        })
        .collect();

    if updates.is_empty() {
        return Ok(());
    }

    let tx = conn.transaction()?;
    for updated in updates {
        if let Some(id) = updated.id {
            update_row(&tx, id, &updated)?;
        }
    }
    tx.commit()?;
    Ok(())
}

fn deduplicate_existing_daily_records(conn: &mut Connection) -> CoreResult<()> {
    let records: Vec<ScanRecord> = {
        let mut stmt = conn.prepare(&format!(
            "SELECT {SELECT_COLUMNS} FROM {TABLE_NAME} ORDER BY scanned_at ASC"
        ))?;
        let rows = stmt.query_map([], row_to_record)?;
        let mut list = Vec::new();
        for r in rows {
            list.push(r?);
        }
        list
    };

    if records.len() <= 1 {
        return Ok(());
    }
    let duplicate_ids = ScanDatabase::find_redundant_daily_duplicate_ids(&records);
    if duplicate_ids.is_empty() {
        return Ok(());
    }

    let tx = conn.transaction()?;
    for id in duplicate_ids {
        tx.execute(&format!("DELETE FROM {TABLE_NAME} WHERE id = ?1"), params![id])?;
    }
    tx.commit()?;
    Ok(())
}

fn find_duplicate_on_day_inner(
    conn: &Connection,
    record: &ScanRecord,
) -> CoreResult<Option<ScanRecord>> {
    let (start_of_day, next_day) = ScanDatabase::day_bounds_for(record.scanned_at);
    let start_str = format_db_timestamp(start_of_day);
    let next_str = format_db_timestamp(next_day);
    let trimmed_doc = record.document_number.trim();

    if !trimmed_doc.is_empty() {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM {TABLE_NAME} \
             WHERE scan_status = 'success' AND UPPER(TRIM(document_number)) = ?1 \
             AND scanned_at >= ?2 AND scanned_at < ?3 \
             ORDER BY scanned_at ASC LIMIT 1"
        );
        let found = conn
            .query_row(
                &sql,
                params![trimmed_doc.to_uppercase(), start_str, next_str],
                row_to_record,
            )
            .optional()?;
        Ok(found)
    } else {
        let sql = format!(
            "SELECT {SELECT_COLUMNS} FROM {TABLE_NAME} \
             WHERE scan_status = 'success' AND document_type = ?1 AND TRIM(raw_data) = ?2 \
             AND scanned_at >= ?3 AND scanned_at < ?4 \
             ORDER BY scanned_at ASC LIMIT 1"
        );
        let found = conn
            .query_row(
                &sql,
                params![
                    record.document_type.code(),
                    record.raw_data.trim(),
                    start_str,
                    next_str
                ],
                row_to_record,
            )
            .optional()?;
        Ok(found)
    }
}

fn insert_row(conn: &Connection, record: &ScanRecord) -> CoreResult<i64> {
    conn.execute(
        &format!(
            "INSERT INTO {TABLE_NAME} (
                document_type, scan_source, document_number, old_id_number,
                full_name, date_of_birth, gender, nationality, issuing_country,
                address, issue_date, expiry_date, note, raw_data,
                scan_status, status_message, image_path, scanned_at
            ) VALUES (
                ?1, ?2, ?3, ?4,
                ?5, ?6, ?7, ?8, ?9,
                ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18
            )"
        ),
        params![
            record.document_type.code(),
            record.scan_source.code(),
            record.document_number,
            record.old_id_number,
            record.full_name,
            record.date_of_birth,
            record.gender,
            record.nationality,
            record.issuing_country,
            record.address,
            record.issue_date,
            record.expiry_date,
            record.note,
            record.raw_data,
            record.scan_status.code(),
            record.status_message,
            record.image_path,
            format_db_timestamp(record.scanned_at),
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

fn update_row(conn: &Connection, id: i64, record: &ScanRecord) -> CoreResult<()> {
    conn.execute(
        &format!(
            "UPDATE {TABLE_NAME} SET
                document_type = ?1, scan_source = ?2, document_number = ?3, old_id_number = ?4,
                full_name = ?5, date_of_birth = ?6, gender = ?7, nationality = ?8, issuing_country = ?9,
                address = ?10, issue_date = ?11, expiry_date = ?12, note = ?13, raw_data = ?14,
                scan_status = ?15, status_message = ?16, image_path = ?17, scanned_at = ?18
             WHERE id = ?19"
        ),
        params![
            record.document_type.code(),
            record.scan_source.code(),
            record.document_number,
            record.old_id_number,
            record.full_name,
            record.date_of_birth,
            record.gender,
            record.nationality,
            record.issuing_country,
            record.address,
            record.issue_date,
            record.expiry_date,
            record.note,
            record.raw_data,
            record.scan_status.code(),
            record.status_message,
            record.image_path,
            format_db_timestamp(record.scanned_at),
            id,
        ],
    )?;
    Ok(())
}

fn row_to_record(row: &Row<'_>) -> rusqlite::Result<ScanRecord> {
    let doc_type_str: Option<String> = row.get(1)?;
    let source_str: Option<String> = row.get(2)?;
    let status_str: Option<String> = row.get(15)?;
    let scanned_at_str: Option<String> = row.get(18)?;

    Ok(ScanRecord {
        id: row.get(0)?,
        document_type: DocumentType::from_code(doc_type_str.as_deref()),
        scan_source: ScanSource::from_code(source_str.as_deref()),
        document_number: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        old_id_number: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        full_name: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        date_of_birth: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        gender: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        nationality: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        issuing_country: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        address: row.get::<_, Option<String>>(10)?.unwrap_or_default(),
        issue_date: row.get::<_, Option<String>>(11)?.unwrap_or_default(),
        expiry_date: row.get::<_, Option<String>>(12)?.unwrap_or_default(),
        note: row.get::<_, Option<String>>(13)?.unwrap_or_default(),
        raw_data: row.get::<_, Option<String>>(14)?.unwrap_or_default(),
        scan_status: ScanStatus::from_code(status_str.as_deref()),
        status_message: row.get::<_, Option<String>>(16)?.unwrap_or_default(),
        image_path: row.get::<_, Option<String>>(17)?.unwrap_or_default(),
        scanned_at: parse_db_timestamp(scanned_at_str.as_deref()),
    })
}

fn format_db_timestamp(dt: DateTime<Utc>) -> String {
    dt.to_rfc3339()
}

fn parse_db_timestamp(raw: Option<&str>) -> DateTime<Utc> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Utc::now();
    };
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return dt.with_timezone(&Utc);
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%.f") {
        return naive.and_utc();
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return naive.and_utc();
    }
    Utc::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_record(doc_no: &str, name: &str, dt: DateTime<Utc>) -> ScanRecord {
        ScanRecord {
            id: None,
            document_type: DocumentType::Cccd,
            scan_source: ScanSource::CccdQr,
            document_number: doc_no.to_owned(),
            old_id_number: String::new(),
            full_name: name.to_owned(),
            date_of_birth: "15/05/1995".to_owned(),
            gender: "Nam".to_owned(),
            nationality: "Việt Nam".to_owned(),
            issuing_country: "VNM".to_owned(),
            address: "TP.HCM".to_owned(),
            issue_date: "10/01/2022".to_owned(),
            expiry_date: String::new(),
            note: String::new(),
            raw_data: format!("{doc_no}||{name}|15051995|Nam|TP.HCM|10012022"),
            scan_status: ScanStatus::Success,
            status_message: String::new(),
            image_path: String::new(),
            scanned_at: dt,
        }
    }

    #[test]
    fn sqlite_crud_deduplication_and_filtering() -> CoreResult<()> {
        let db = ScanDatabase::open_in_memory()?;
        let Some(day1_morning) = Utc.with_ymd_and_hms(2025, 5, 10, 8, 0, 0).single() else {
            return Err(CoreError::InvalidInput {
                reason: "invalid test timestamp".to_owned(),
            });
        };
        let Some(day1_evening) = Utc.with_ymd_and_hms(2025, 5, 10, 18, 0, 0).single() else {
            return Err(CoreError::InvalidInput {
                reason: "invalid test timestamp".to_owned(),
            });
        };
        let Some(day2_morning) = Utc.with_ymd_and_hms(2025, 5, 11, 9, 0, 0).single() else {
            return Err(CoreError::InvalidInput {
                reason: "invalid test timestamp".to_owned(),
            });
        };

        let first = db.insert_if_not_duplicate_today(
            &sample_record("079095001234", "Nguyễn Văn An", day1_morning),
            false,
            "",
            "",
        )?;
        assert!(!first.is_duplicate_today);
        assert!(first.record.id.is_some());

        // Same day duplicate with duplicate audit logging enabled
        let dup = db.insert_if_not_duplicate_today(
            &sample_record("079095001234", "Nguyễn Văn An", day1_evening),
            true,
            "Đã quét trùng trong ngày",
            "",
        )?;
        assert!(dup.is_duplicate_today);
        assert_eq!(dup.record.id, first.record.id);
        assert_eq!(db.get_total_count()?, 2);

        // Next day should succeed as a fresh record
        let next_day = db.insert_if_not_duplicate_today(
            &sample_record("079095001234", "Nguyễn Văn An", day2_morning),
            false,
            "",
            "",
        )?;
        assert!(!next_day.is_duplicate_today);
        assert_eq!(db.get_total_count()?, 3);

        // Update note and search by note
        let mut updated = first.record.clone();
        updated.note = "Khách VIP phòng 501".to_owned();
        db.update(&updated)?;

        let found = db.get_all(&HistoryQuery {
            query: "VIP".to_owned(),
            scan_status: Some(ScanStatus::Success),
            ..HistoryQuery::default()
        })?;
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, first.record.id);

        // Delete one and delete all
        if let Some(id) = first.record.id {
            db.delete(id)?;
        }
        assert_eq!(db.get_total_count()?, 2);

        db.delete_all()?;
        assert_eq!(db.get_total_count()?, 0);
        Ok(())
    }
}
