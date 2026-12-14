use rusqlite::{params, Connection, Result as SqlResult};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureRecord {
    pub id: String,
    pub kind: String, // "screenshot" | "scroll" | "recording" | "gif" | "ocr_only"
    pub title: String,
    pub file_path: String,
    pub thumb_path: Option<String>,
    pub width: u32,
    pub height: u32,
    pub duration_ms: Option<u64>,
    pub file_size_bytes: u64,
    pub source_app: Option<String>,
    pub ocr_text: String,
    pub ocr_blocks_json: Option<String>,
    pub tags: String,
    pub is_favorite: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryQuery {
    pub search: Option<String>,
    pub kind: Option<String>,
    pub favorites_only: Option<bool>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryStats {
    pub total_items: u64,
    pub screenshots: u64,
    pub recordings: u64,
    pub ocr_indexed: u64,
    pub total_bytes: u64,
}

pub struct Database {
    conn: Connection,
}

/// Escapes `%`, `_`, and `\` for SQLite `LIKE ... ESCAPE '\'`.
fn escape_like_pattern(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 4);
    out.push('%');
    for ch in raw.chars() {
        match ch {
            '\\' | '%' | '_' => {
                out.push('\\');
                out.push(ch);
            }
            _ => out.push(ch),
        }
    }
    out.push('%');
    out
}

/// Builds a safe SQLite FTS5 prefix query expression that never fails on quotes, operators,
/// or standalone punctuation tokens, and folds Vietnamese `đ`/`Đ` -> `d` to match `captures_fts`.
fn build_safe_fts5_query(raw: &str) -> Option<String> {
    let mut tokens: Vec<String> = Vec::new();
    for tok in raw.split_whitespace() {
        let clean: String = tok
            .chars()
            .filter(|c| c.is_alphanumeric() || *c == '_')
            .map(|c| match c {
                'đ' => 'd',
                'Đ' => 'D',
                other => other,
            })
            .collect();
        let trimmed = clean.trim();
        if !trimmed.is_empty() && trimmed.chars().any(|c| c.is_alphanumeric()) {
            tokens.push(format!("\"{trimmed}\"*"));
        }
    }
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" "))
    }
}

fn normalize_path_for_match(p: &str) -> String {
    let trimmed = p
        .trim()
        .strip_prefix(r"\\?\")
        .unwrap_or(p.trim());
    #[cfg(target_os = "windows")]
    {
        trimmed.replace('/', "\\").to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        trimmed.to_string()
    }
}

impl Database {
    pub fn open(path: &Path) -> SqlResult<Self> {
        let conn = Connection::open(path)?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> SqlResult<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    fn migrate(&self) -> SqlResult<()> {
        self.conn.execute_batch(
            r#"
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS captures (
                id TEXT PRIMARY KEY,
                kind TEXT NOT NULL CHECK(kind IN ('screenshot', 'scroll', 'recording', 'gif', 'ocr_only')),
                title TEXT NOT NULL,
                file_path TEXT NOT NULL,
                thumb_path TEXT,
                width INTEGER NOT NULL,
                height INTEGER NOT NULL,
                duration_ms INTEGER,
                file_size_bytes INTEGER NOT NULL DEFAULT 0,
                source_app TEXT,
                ocr_text TEXT NOT NULL DEFAULT '',
                ocr_blocks_json TEXT,
                tags TEXT NOT NULL DEFAULT '',
                is_favorite INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_captures_created_at ON captures(created_at DESC);
            CREATE INDEX IF NOT EXISTS idx_captures_kind ON captures(kind);
            "#,
        )?;

        // Upgrade legacy FTS5 table (remove_diacritics 0 or external-content) -> standalone
        // `remove_diacritics 2` + `đ/Đ -> d/D` folding so Vietnamese searches work both with and
        // without diacritics ("hoa don" -> "Hóa đơn").
        let existing_fts_sql: Option<String> = self
            .conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE type='table' AND name='captures_fts'",
                [],
                |row| row.get(0),
            )
            .ok();

        let needs_fts_rebuild = match existing_fts_sql.as_deref() {
            Some(sql) if sql.contains("remove_diacritics 0") || sql.contains("content='captures'") => {
                self.conn.execute_batch(
                    r#"
                    DROP TRIGGER IF EXISTS captures_ai;
                    DROP TRIGGER IF EXISTS captures_ad;
                    DROP TRIGGER IF EXISTS captures_au;
                    DROP TABLE IF EXISTS captures_fts;
                    "#,
                )?;
                true
            }
            None => true,
            _ => false,
        };

        self.conn.execute_batch(
            r#"
            CREATE VIRTUAL TABLE IF NOT EXISTS captures_fts USING fts5(
                title,
                source_app,
                ocr_text,
                tags,
                tokenize='unicode61 remove_diacritics 2'
            );

            CREATE TRIGGER IF NOT EXISTS captures_ai AFTER INSERT ON captures BEGIN
                INSERT INTO captures_fts(rowid, title, source_app, ocr_text, tags)
                VALUES (
                    new.rowid,
                    REPLACE(REPLACE(new.title, 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(COALESCE(new.source_app, ''), 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(new.ocr_text, 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(new.tags, 'đ', 'd'), 'Đ', 'D')
                );
            END;

            CREATE TRIGGER IF NOT EXISTS captures_ad AFTER DELETE ON captures BEGIN
                DELETE FROM captures_fts WHERE rowid = old.rowid;
            END;

            DROP TRIGGER IF EXISTS captures_au;
            CREATE TRIGGER captures_au AFTER UPDATE OF title, source_app, ocr_text, tags ON captures BEGIN
                DELETE FROM captures_fts WHERE rowid = old.rowid;
                INSERT INTO captures_fts(rowid, title, source_app, ocr_text, tags)
                VALUES (
                    new.rowid,
                    REPLACE(REPLACE(new.title, 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(COALESCE(new.source_app, ''), 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(new.ocr_text, 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(new.tags, 'đ', 'd'), 'Đ', 'D')
                );
            END;
            "#,
        )?;

        if needs_fts_rebuild {
            self.conn.execute_batch(
                r#"
                DELETE FROM captures_fts;
                INSERT INTO captures_fts(rowid, title, source_app, ocr_text, tags)
                SELECT
                    rowid,
                    REPLACE(REPLACE(title, 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(COALESCE(source_app, ''), 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(ocr_text, 'đ', 'd'), 'Đ', 'D'),
                    REPLACE(REPLACE(tags, 'đ', 'd'), 'Đ', 'D')
                FROM captures;
                "#,
            )?;
        }
        Ok(())
    }

    pub fn insert_capture(&self, record: &CaptureRecord) -> SqlResult<()> {
        self.conn.execute(
            r#"
            INSERT INTO captures (
                id, kind, title, file_path, thumb_path, width, height, duration_ms,
                file_size_bytes, source_app, ocr_text, ocr_blocks_json, tags, is_favorite, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
            "#,
            params![
                record.id,
                record.kind,
                record.title,
                record.file_path,
                record.thumb_path,
                record.width,
                record.height,
                record.duration_ms.map(|d| d as i64),
                record.file_size_bytes as i64,
                record.source_app,
                record.ocr_text,
                record.ocr_blocks_json,
                record.tags,
                if record.is_favorite { 1 } else { 0 },
                record.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn get_capture(&self, id: &str) -> SqlResult<Option<CaptureRecord>> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT id, kind, title, file_path, thumb_path, width, height, duration_ms,
                   file_size_bytes, source_app, ocr_text, ocr_blocks_json, tags, is_favorite, created_at
            FROM captures WHERE id = ?1
            "#,
        )?;
        let mut rows = stmt.query(params![id])?;
        if let Some(row) = rows.next()? {
            Ok(Some(Self::row_to_record(row)?))
        } else {
            Ok(None)
        }
    }

    pub fn has_tracked_path(&self, target_path: &str) -> bool {
        let norm_target = normalize_path_for_match(target_path);
        if norm_target.is_empty() {
            return false;
        }
        // Fast exact index/equality check first
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT 1 FROM captures WHERE file_path = ?1 OR thumb_path = ?1 LIMIT 1")
        {
            if stmt.query_row(params![target_path], |_| Ok(1)).is_ok() {
                return true;
            }
        }
        // Windows case-insensitive & slash/verbatim-prefix normalized fallback
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT file_path, thumb_path FROM captures")
        else {
            return false;
        };
        let Ok(rows) = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
        }) else {
            return false;
        };
        for row in rows.flatten() {
            if normalize_path_for_match(&row.0) == norm_target {
                return true;
            }
            if let Some(ref tp) = row.1 {
                if normalize_path_for_match(tp) == norm_target {
                    return true;
                }
            }
        }
        false
    }

    pub fn update_ocr(&self, id: &str, ocr_text: &str, ocr_blocks_json: Option<&str>) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE captures SET ocr_text = ?2, ocr_blocks_json = ?3 WHERE id = ?1",
            params![id, ocr_text, ocr_blocks_json],
        )?;
        Ok(())
    }

    pub fn update_file_size(&self, id: &str, file_size_bytes: u64) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE captures SET file_size_bytes = ?2 WHERE id = ?1",
            params![id, file_size_bytes as i64],
        )?;
        Ok(())
    }

    pub fn update_dimensions_and_size(
        &self,
        id: &str,
        width: u32,
        height: u32,
        file_size_bytes: u64,
    ) -> SqlResult<()> {
        self.conn.execute(
            "UPDATE captures SET width = ?2, height = ?3, file_size_bytes = ?4 WHERE id = ?1",
            params![id, width as i64, height as i64, file_size_bytes as i64],
        )?;
        Ok(())
    }

    pub fn update_meta(
        &self,
        id: &str,
        title: Option<&str>,
        tags: Option<&str>,
        is_favorite: Option<bool>,
    ) -> SqlResult<()> {
        if title.is_none() && tags.is_none() && is_favorite.is_none() {
            return Ok(());
        }
        let fav_int = is_favorite.map(|f| if f { 1i64 } else { 0i64 });
        if title.is_none() && tags.is_none() {
            // Favorite-only update avoids touching FTS5-indexed columns altogether
            self.conn.execute(
                "UPDATE captures SET is_favorite = ?2 WHERE id = ?1",
                params![id, fav_int.unwrap_or(0)],
            )?;
        } else {
            self.conn.execute(
                "UPDATE captures
                 SET title = COALESCE(?2, title),
                     tags = COALESCE(?3, tags),
                     is_favorite = COALESCE(?4, is_favorite)
                 WHERE id = ?1",
                params![id, title, tags, fav_int],
            )?;
        }
        Ok(())
    }

    pub fn delete_capture(&self, id: &str) -> SqlResult<Option<CaptureRecord>> {
        let existing = self.get_capture(id)?;
        if existing.is_some() {
            self.conn
                .execute("DELETE FROM captures WHERE id = ?1", params![id])?;
        }
        Ok(existing)
    }

    pub fn list_captures(&self, query: &LibraryQuery) -> SqlResult<Vec<CaptureRecord>> {
        let limit = query.limit.unwrap_or(100) as i64;
        let offset = query.offset.unwrap_or(0) as i64;
        let search_trimmed = query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        let mut results = Vec::new();
        let fav_flag = if query.favorites_only.unwrap_or(false) { 1 } else { 0 };

        if let Some(q) = search_trimmed {
            if let Some(fts_expr) = build_safe_fts5_query(q) {
                // Fast indexed FTS5 lookup first (no full-table OR LIKE scan!)
                let sql = r#"
                    SELECT c.id, c.kind, c.title, c.file_path, c.thumb_path, c.width, c.height,
                           c.duration_ms, c.file_size_bytes, c.source_app, c.ocr_text,
                           c.ocr_blocks_json, c.tags, c.is_favorite, c.created_at
                    FROM captures c
                    JOIN captures_fts f ON f.rowid = c.rowid
                    WHERE captures_fts MATCH ?1
                      AND (?2 IS NULL OR c.kind = ?2)
                      AND (?3 = 0 OR c.is_favorite = 1)
                    ORDER BY c.created_at DESC
                    LIMIT ?4 OFFSET ?5
                "#;
                let mut stmt = self.conn.prepare(sql)?;
                let rows = stmt.query_map(
                    params![fts_expr, query.kind, fav_flag, limit, offset],
                    Self::row_to_record,
                )?;
                for item in rows {
                    results.push(item?);
                }
            }

            // Fallback to escaped LIKE substring search only when FTS5 returned 0 rows (e.g., mid-word or pure punctuation)
            if results.is_empty() {
                let like_pattern = escape_like_pattern(q);
                let sql = r#"
                    SELECT c.id, c.kind, c.title, c.file_path, c.thumb_path, c.width, c.height,
                           c.duration_ms, c.file_size_bytes, c.source_app, c.ocr_text,
                           c.ocr_blocks_json, c.tags, c.is_favorite, c.created_at
                    FROM captures c
                    WHERE (
                        c.title LIKE ?1 ESCAPE '\'
                        OR c.ocr_text LIKE ?1 ESCAPE '\'
                        OR c.tags LIKE ?1 ESCAPE '\'
                        OR COALESCE(c.source_app, '') LIKE ?1 ESCAPE '\'
                    )
                      AND (?2 IS NULL OR c.kind = ?2)
                      AND (?3 = 0 OR c.is_favorite = 1)
                    ORDER BY c.created_at DESC
                    LIMIT ?4 OFFSET ?5
                "#;
                let mut stmt = self.conn.prepare(sql)?;
                let rows = stmt.query_map(
                    params![like_pattern, query.kind, fav_flag, limit, offset],
                    Self::row_to_record,
                )?;
                for item in rows {
                    results.push(item?);
                }
            }
        } else {
            let sql = r#"
                SELECT id, kind, title, file_path, thumb_path, width, height,
                       duration_ms, file_size_bytes, source_app, ocr_text,
                       ocr_blocks_json, tags, is_favorite, created_at
                FROM captures
                WHERE (?1 IS NULL OR kind = ?1)
                  AND (?2 = 0 OR is_favorite = 1)
                ORDER BY created_at DESC
                LIMIT ?3 OFFSET ?4
            "#;
            let mut stmt = self.conn.prepare(sql)?;
            let rows = stmt.query_map(
                params![query.kind, fav_flag, limit, offset],
                Self::row_to_record,
            )?;
            for item in rows {
                results.push(item?);
            }
        }

        Ok(results)
    }

    pub fn stats(&self) -> SqlResult<LibraryStats> {
        let mut stmt = self.conn.prepare(
            r#"
            SELECT
                COUNT(*),
                SUM(CASE WHEN kind IN ('screenshot', 'scroll') THEN 1 ELSE 0 END),
                SUM(CASE WHEN kind IN ('recording', 'gif') THEN 1 ELSE 0 END),
                SUM(CASE WHEN LENGTH(TRIM(ocr_text)) > 0 THEN 1 ELSE 0 END),
                COALESCE(SUM(file_size_bytes), 0)
            FROM captures
            "#,
        )?;
        stmt.query_row([], |row| {
            Ok(LibraryStats {
                total_items: row.get::<_, i64>(0).unwrap_or(0) as u64,
                screenshots: row.get::<_, Option<i64>>(1)?.unwrap_or(0) as u64,
                recordings: row.get::<_, Option<i64>>(2)?.unwrap_or(0) as u64,
                ocr_indexed: row.get::<_, Option<i64>>(3)?.unwrap_or(0) as u64,
                total_bytes: row.get::<_, Option<i64>>(4)?.unwrap_or(0) as u64,
            })
        })
    }

    fn row_to_record(row: &rusqlite::Row<'_>) -> SqlResult<CaptureRecord> {
        Ok(CaptureRecord {
            id: row.get(0)?,
            kind: row.get(1)?,
            title: row.get(2)?,
            file_path: row.get(3)?,
            thumb_path: row.get(4)?,
            width: row.get::<_, i64>(5)? as u32,
            height: row.get::<_, i64>(6)? as u32,
            duration_ms: row.get::<_, Option<i64>>(7)?.map(|v| v as u64),
            file_size_bytes: row.get::<_, i64>(8)? as u64,
            source_app: row.get(9)?,
            ocr_text: row.get(10)?,
            ocr_blocks_json: row.get(11)?,
            tags: row.get(12)?,
            is_favorite: row.get::<_, i64>(13)? != 0,
            created_at: row.get(14)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts5_searches_vietnamese_with_and_without_diacritics_and_handles_quotes_wildcards() {
        let db = Database::open_in_memory().expect("in-memory db");
        let rec = CaptureRecord {
            id: "cap-1".into(),
            kind: "screenshot".into(),
            title: "Hóa đơn tháng 12".into(),
            file_path: "C:/tmp/test.png".into(),
            thumb_path: None,
            width: 1920,
            height: 1080,
            duration_ms: None,
            file_size_bytes: 123456,
            source_app: Some("Microsoft Edge".into()),
            ocr_text: "Hệ thống nhận diện chữ quang học cục bộ MinCapture".into(),
            ocr_blocks_json: None,
            tags: "finance,ocr".into(),
            is_favorite: true,
            created_at: "2026-12-07T17:30:00Z".into(),
        };
        db.insert_capture(&rec).expect("insert");

        // Exact Vietnamese diacritics
        let found = db
            .list_captures(&LibraryQuery {
                search: Some("quang học".into()),
                kind: None,
                favorites_only: None,
                limit: Some(10),
                offset: Some(0),
            })
            .expect("query diacritics");
        assert_eq!(found.len(), 1);

        // Accent-insensitive Vietnamese search
        let found_no_accents = db
            .list_captures(&LibraryQuery {
                search: Some("hoa don".into()),
                kind: None,
                favorites_only: None,
                limit: Some(10),
                offset: Some(0),
            })
            .expect("query accent-insensitive");
        assert_eq!(found_no_accents.len(), 1);
        assert_eq!(found_no_accents[0].id, "cap-1");

        // Quotes and FTS5 operators MUST NOT crash!
        let quote_res = db
            .list_captures(&LibraryQuery {
                search: Some("\"\"\" * ()".into()),
                kind: None,
                favorites_only: None,
                limit: Some(10),
                offset: Some(0),
            })
            .expect("quotes must not error");
        assert!(quote_res.is_empty());

        // `%` must be treated literally, NOT as SQL wildcard matching every row
        let pct_res = db
            .list_captures(&LibraryQuery {
                search: Some("%".into()),
                kind: None,
                favorites_only: None,
                limit: Some(10),
                offset: Some(0),
            })
            .expect("percent must not match all");
        assert!(pct_res.is_empty());

        let stats = db.stats().expect("stats");
        assert_eq!(stats.total_items, 1);
        assert_eq!(stats.ocr_indexed, 1);

        // Windows case-insensitive & slash-normalized tracked path matching
        assert!(db.has_tracked_path("C:/tmp/test.png"));
        assert!(db.has_tracked_path(r"c:\TMP\TEST.PNG"));
        assert!(!db.has_tracked_path(r"C:\tmp\other.png"));
    }
}
