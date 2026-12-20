use crate::model::{ClipItem, ClipKind, NewClip, SearchQuery, SearchResponse};
use image::imageops::FilterType;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use parking_lot::{Mutex, RwLock};
use rusqlite::{params, Connection, OptionalExtension};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Fixed 24-hour retention window for unpinned clipboard items (in milliseconds).
pub const UNPINNED_TTL_MS: i64 = 24 * 60 * 60 * 1000;

struct HotCache {
    /// Lightweight metadata (same projection as `list_filtered_locked`), kept sorted by (pinned DESC, updated_at DESC).
    items: Vec<ClipItem>,
    dirty: bool,
}

impl HotCache {
    fn new_dirty() -> Self {
        Self {
            items: Vec::new(),
            dirty: true,
        }
    }

    fn sort_items(&mut self) {
        self.items.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
    }
}

fn to_hot_item(mut item: ClipItem) -> ClipItem {
    if item.kind != ClipKind::Color {
        item.text_content = None;
    }
    item.html_content = None;
    item
}

pub struct Storage {
    conn: Mutex<Connection>,
    read_conn: Mutex<Connection>,
    hot_cache: RwLock<HotCache>,
    blobs_dir: PathBuf,
    ttl_ms: AtomicI64,
}

impl Storage {
    pub fn open(data_dir: &Path) -> Result<Self, String> {
        fs::create_dir_all(data_dir).map_err(|e| format!("Failed to create data dir: {e}"))?;
        let blobs_dir = data_dir.join("blobs");
        fs::create_dir_all(&blobs_dir).map_err(|e| format!("Failed to create blobs dir: {e}"))?;

        let db_path = data_dir.join("klip.db");
        let conn = Connection::open(&db_path).map_err(|e| format!("Failed to open SQLite: {e}"))?;
        Self::init_schema(&conn)?;

        // Dedicated reader connection for lock-free WAL concurrent searches
        let read_conn =
            Connection::open(&db_path).map_err(|e| format!("Failed to open SQLite reader: {e}"))?;
        read_conn
            .execute_batch(
                "
                PRAGMA query_only = ON;
                PRAGMA temp_store = MEMORY;
                PRAGMA busy_timeout = 3000;
                ",
            )
            .map_err(|e| format!("Failed to configure SQLite reader: {e}"))?;

        Ok(Self {
            conn: Mutex::new(conn),
            read_conn: Mutex::new(read_conn),
            hot_cache: RwLock::new(HotCache::new_dirty()),
            blobs_dir,
            ttl_ms: AtomicI64::new(UNPINNED_TTL_MS),
        })
    }

    #[cfg(test)]
    pub fn open_in_memory(blobs_dir: PathBuf) -> Result<Self, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static MEM_ID: AtomicU64 = AtomicU64::new(0);
        fs::create_dir_all(&blobs_dir).map_err(|e| format!("Failed to create blobs dir: {e}"))?;
        let uri = format!(
            "file:klip_mem_{}_{}?mode=memory&cache=shared",
            std::process::id(),
            MEM_ID.fetch_add(1, Ordering::Relaxed)
        );
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
            | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
            | rusqlite::OpenFlags::SQLITE_OPEN_URI;
        let conn = Connection::open_with_flags(&uri, flags)
            .map_err(|e| format!("SQLite in-memory error: {e}"))?;
        Self::init_schema(&conn)?;
        let read_conn = Connection::open_with_flags(&uri, flags)
            .map_err(|e| format!("SQLite in-memory reader error: {e}"))?;
        Ok(Self {
            conn: Mutex::new(conn),
            read_conn: Mutex::new(read_conn),
            hot_cache: RwLock::new(HotCache::new_dirty()),
            blobs_dir,
            ttl_ms: AtomicI64::new(UNPINNED_TTL_MS),
        })
    }

    pub fn blobs_dir(&self) -> &Path {
        &self.blobs_dir
    }

    /// Configures unpinned clip retention in hours (`0` disables automatic TTL expiration).
    pub fn set_retention_hours(&self, hours: u32) {
        let next_ms = if hours == 0 {
            0
        } else {
            (hours as i64).saturating_mul(60 * 60 * 1000)
        };
        let prev = self.ttl_ms.swap(next_ms, Ordering::SeqCst);
        if prev != next_ms {
            self.hot_cache.write().dirty = true;
        }
    }

    fn effective_cutoff_ms(&self, now_ms: i64) -> i64 {
        let ttl = self.ttl_ms.load(Ordering::Relaxed);
        if ttl <= 0 {
            0
        } else {
            now_ms.saturating_sub(ttl)
        }
    }

    pub fn warm_hot_cache(&self) -> Result<(), String> {
        let cutoff = self.effective_cutoff_ms(now_millis());
        self.ensure_hot_cache_loaded(cutoff)
    }

    fn ensure_hot_cache_loaded(&self, cutoff_ms: i64) -> Result<(), String> {
        if !self.hot_cache.read().dirty {
            return Ok(());
        }
        let conn = self.read_conn.lock();
        let mut cache = self.hot_cache.write();
        if !cache.dirty {
            return Ok(());
        }
        let mut stmt = conn
            .prepare(
                "SELECT id, content_hash, kind,
                        CASE WHEN kind = 'color' THEN text_content ELSE NULL END,
                        NULL,
                        preview_text, blob_path, thumb_path, image_width, image_height,
                        byte_size, source_app, source_title, pinned, collection,
                        created_at, updated_at, use_count, paste_count, last_pasted_at
                 FROM clips
                 WHERE pinned = 1 OR created_at >= ?1
                 ORDER BY pinned DESC, updated_at DESC",
            )
            .map_err(|e| format!("hot_cache prepare failed: {e}"))?;
        let rows = stmt
            .query_map(params![cutoff_ms], row_to_clip)
            .map_err(|e| format!("hot_cache query failed: {e}"))?;
        cache.items = rows.filter_map(Result::ok).collect();
        cache.dirty = false;
        Ok(())
    }

    fn init_schema(conn: &Connection) -> Result<(), String> {
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA synchronous = NORMAL;
            PRAGMA temp_store = MEMORY;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 3000;

            CREATE TABLE IF NOT EXISTS clips (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                content_hash TEXT NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                text_content TEXT,
                html_content TEXT,
                preview_text TEXT NOT NULL,
                blob_path TEXT,
                thumb_path TEXT,
                image_width INTEGER,
                image_height INTEGER,
                byte_size INTEGER NOT NULL DEFAULT 0,
                source_app TEXT,
                source_title TEXT,
                pinned INTEGER NOT NULL DEFAULT 0,
                collection TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                use_count INTEGER NOT NULL DEFAULT 1,
                paste_count INTEGER NOT NULL DEFAULT 0,
                last_pasted_at INTEGER
            );

            DROP INDEX IF EXISTS idx_clips_pinned_updated;
            CREATE INDEX idx_clips_pinned_updated
                ON clips (pinned DESC, updated_at DESC, created_at);
            CREATE INDEX IF NOT EXISTS idx_clips_kind_updated
                ON clips (kind, updated_at DESC);
            DROP INDEX IF EXISTS idx_clips_kind_pinned_updated;
            CREATE INDEX idx_clips_kind_pinned_updated
                ON clips (kind, pinned DESC, updated_at DESC, created_at);
            CREATE INDEX IF NOT EXISTS idx_clips_blob_path
                ON clips (blob_path) WHERE blob_path IS NOT NULL;
            CREATE INDEX IF NOT EXISTS idx_clips_thumb_path
                ON clips (thumb_path) WHERE thumb_path IS NOT NULL;
            CREATE INDEX IF NOT EXISTS idx_clips_pinned_created
                ON clips (pinned, created_at);

            CREATE VIRTUAL TABLE IF NOT EXISTS clips_fts USING fts5(
                preview_text,
                text_content,
                source_app,
                content='clips',
                content_rowid='id',
                tokenize='trigram case_sensitive 0'
            );

            CREATE TRIGGER IF NOT EXISTS clips_ai AFTER INSERT ON clips BEGIN
                INSERT INTO clips_fts(rowid, preview_text, text_content, source_app)
                VALUES (new.id, new.preview_text, COALESCE(new.text_content, ''), COALESCE(new.source_app, ''));
            END;

            CREATE TRIGGER IF NOT EXISTS clips_ad AFTER DELETE ON clips BEGIN
                INSERT INTO clips_fts(clips_fts, rowid, preview_text, text_content, source_app)
                VALUES ('delete', old.id, old.preview_text, COALESCE(old.text_content, ''), COALESCE(old.source_app, ''));
            END;

            DROP TRIGGER IF EXISTS clips_au;
            CREATE TRIGGER clips_au AFTER UPDATE OF preview_text, text_content, source_app ON clips BEGIN
                INSERT INTO clips_fts(clips_fts, rowid, preview_text, text_content, source_app)
                VALUES ('delete', old.id, old.preview_text, COALESCE(old.text_content, ''), COALESCE(old.source_app, ''));
                INSERT INTO clips_fts(rowid, preview_text, text_content, source_app)
                VALUES (new.id, new.preview_text, COALESCE(new.text_content, ''), COALESCE(new.source_app, ''));
            END;
            ",
        )
        .map_err(|e| format!("Failed to initialize SQLite schema: {e}"))?;

        // Idempotent migration for existing databases lacking paste tracking columns.
        let mut cols = Vec::new();
        {
            let mut stmt = conn
                .prepare("PRAGMA table_info(clips)")
                .map_err(|e| format!("Failed to inspect clips schema: {e}"))?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(1))
                .map_err(|e| format!("Failed to query clips schema: {e}"))?;
            for name in rows.flatten() {
                cols.push(name);
            }
        }
        if !cols.iter().any(|c| c == "paste_count") {
            conn.execute(
                "ALTER TABLE clips ADD COLUMN paste_count INTEGER NOT NULL DEFAULT 0",
                [],
            )
            .map_err(|e| format!("Failed to migrate paste_count column: {e}"))?;
        }
        if !cols.iter().any(|c| c == "last_pasted_at") {
            conn.execute("ALTER TABLE clips ADD COLUMN last_pasted_at INTEGER", [])
                .map_err(|e| format!("Failed to migrate last_pasted_at column: {e}"))?;
        }
        Ok(())
    }

    pub fn save_image_blob(
        &self,
        png_bytes: &[u8],
    ) -> Result<(String, String, String, u32, u32), String> {
        let hash = blake3::hash(png_bytes).to_hex().to_string();
        let blob_path = self.blobs_dir.join(format!("{hash}.png"));
        let thumb_path = self.blobs_dir.join(format!("{hash}_thumb.png"));

        let decoded =
            image::load_from_memory(png_bytes).map_err(|e| format!("Invalid image data: {e}"))?;
        let width = decoded.width();
        let height = decoded.height();

        if !blob_path.exists() {
            fs::write(&blob_path, png_bytes)
                .map_err(|e| format!("Failed to write image blob: {e}"))?;
        }
        if !thumb_path.exists() {
            let thumb = decoded.resize(128, 128, FilterType::Triangle);
            thumb
                .save(&thumb_path)
                .map_err(|e| format!("Failed to write thumbnail: {e}"))?;
        }

        Ok((
            hash,
            blob_path.to_string_lossy().into_owned(),
            thumb_path.to_string_lossy().into_owned(),
            width,
            height,
        ))
    }

    pub fn save_file_thumbnail(&self, source_path: &Path) -> Option<(String, u32, u32)> {
        let meta = fs::metadata(source_path).ok()?;
        if !meta.is_file() || meta.len() == 0 || meta.len() > 25 * 1024 * 1024 {
            return None;
        }
        let decoded = image::open(source_path).ok()?;
        let width = decoded.width();
        let height = decoded.height();

        let modified_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let key = format!("{}|{}|{}", source_path.to_string_lossy(), meta.len(), modified_ns);
        let hash = blake3::hash(key.as_bytes()).to_hex().to_string();
        let thumb_path = self.blobs_dir.join(format!("{hash}_filethumb.png"));

        if !thumb_path.exists() {
            let thumb = decoded.resize(128, 128, FilterType::Triangle);
            thumb.save(&thumb_path).ok()?;
        }

        Some((thumb_path.to_string_lossy().into_owned(), width, height))
    }

    pub fn upsert_clip(&self, item: NewClip, max_history_items: usize) -> Result<ClipItem, String> {
        let now = now_millis();
        let cutoff = self.effective_cutoff_ms(now);
        let conn = self.conn.lock();
        let purged_ids = if cutoff > 0 {
            Self::purge_expired_locked(
                &conn,
                cutoff,
                item.blob_path.as_deref(),
                item.thumb_path.as_deref(),
            )?
        } else {
            Vec::new()
        };

        let existing_id: Option<i64> = conn
            .query_row(
                "SELECT id FROM clips WHERE content_hash = ?1",
                params![item.content_hash],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| format!("Lookup failed: {e}"))?;

        let mut pruned_ids = Vec::new();
        let id = if let Some(id) = existing_id {
            conn.execute(
                "UPDATE clips
                 SET updated_at = ?1,
                     use_count = use_count + 1,
                     source_app = COALESCE(?2, source_app),
                     source_title = COALESCE(?3, source_title)
                 WHERE id = ?4",
                params![now, item.source_app, item.source_title, id],
            )
            .map_err(|e| format!("Update clip failed: {e}"))?;
            id
        } else {
            conn.execute(
                "INSERT INTO clips (
                    content_hash, kind, text_content, html_content, preview_text,
                    blob_path, thumb_path, image_width, image_height, byte_size,
                    source_app, source_title, pinned, collection, created_at, updated_at, use_count
                ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, 0, NULL, ?13, ?13, 1)",
                params![
                    item.content_hash,
                    item.kind.as_str(),
                    item.text_content,
                    item.html_content,
                    item.preview_text,
                    item.blob_path,
                    item.thumb_path,
                    item.image_width,
                    item.image_height,
                    item.byte_size as i64,
                    item.source_app,
                    item.source_title,
                    now,
                ],
            )
            .map_err(|e| format!("Insert clip failed: {e}"))?;
            let new_id = conn.last_insert_rowid();
            pruned_ids = Self::prune_excess_locked(&conn, max_history_items)?;
            new_id
        };

        let saved = Self::get_by_id_locked(&conn, id)?
            .ok_or_else(|| "Inserted clip could not be retrieved".to_string())?;

        // Write-through update of in-memory hot index while holding `conn` so SQLite & cache order never invert
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                if !purged_ids.is_empty() || !pruned_ids.is_empty() {
                    cache
                        .items
                        .retain(|c| !purged_ids.contains(&c.id) && !pruned_ids.contains(&c.id));
                }
                let hot = to_hot_item(saved.clone());
                if let Some(pos) = cache.items.iter().position(|c| c.id == hot.id) {
                    cache.items[pos] = hot;
                } else {
                    cache.items.push(hot);
                }
                cache.sort_items();
            }
        }
        drop(conn);
        Ok(saved)
    }

    pub fn get_by_id(&self, id: i64) -> Result<Option<ClipItem>, String> {
        let conn = self.read_conn.lock();
        Self::get_by_id_locked(&conn, id)
    }

    /// Records a successful paste without mutating `updated_at` or reordering the list (Spatial Stability).
    pub fn mark_pasted(&self, id: i64) -> Result<(), String> {
        let now = now_millis();
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE clips SET paste_count = paste_count + 1, last_pasted_at = ?1 WHERE id = ?2",
            params![now, id],
        )
        .map_err(|e| format!("mark_pasted failed: {e}"))?;
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                if let Some(item) = cache.items.iter_mut().find(|c| c.id == id) {
                    item.paste_count += 1;
                    item.last_pasted_at = Some(now);
                }
            }
        }
        drop(conn);
        Ok(())
    }

    pub fn touch_used(&self, id: i64) -> Result<(), String> {
        self.mark_pasted(id)
    }

    pub fn toggle_pin(&self, id: i64) -> Result<ClipItem, String> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE clips SET pinned = CASE WHEN pinned = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![id],
        )
        .map_err(|e| format!("toggle_pin failed: {e}"))?;
        let updated =
            Self::get_by_id_locked(&conn, id)?.ok_or_else(|| "Clip not found".to_string())?;
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                if let Some(item) = cache.items.iter_mut().find(|c| c.id == id) {
                    item.pinned = updated.pinned;
                    cache.sort_items();
                } else {
                    cache.items.push(to_hot_item(updated.clone()));
                    cache.sort_items();
                }
            }
        }
        drop(conn);
        Ok(updated)
    }

    pub fn update_collection(&self, id: i64, collection: Option<String>) -> Result<ClipItem, String> {
        let conn = self.conn.lock();
        let cleaned = collection
            .map(|c| c.trim().to_string())
            .filter(|c| !c.is_empty());
        conn.execute(
            "UPDATE clips SET collection = ?1 WHERE id = ?2",
            params![cleaned, id],
        )
        .map_err(|e| format!("update_collection failed: {e}"))?;
        let updated =
            Self::get_by_id_locked(&conn, id)?.ok_or_else(|| "Clip not found".to_string())?;
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                if let Some(item) = cache.items.iter_mut().find(|c| c.id == id) {
                    item.collection = updated.collection.clone();
                }
            }
        }
        drop(conn);
        Ok(updated)
    }

    pub fn delete_clip(&self, id: i64) -> Result<(), String> {
        let conn = self.conn.lock();
        let paths: Option<(Option<String>, Option<String>)> = conn
            .query_row(
                "SELECT blob_path, thumb_path FROM clips WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| format!("delete_clip lookup failed: {e}"))?;

        conn.execute("DELETE FROM clips WHERE id = ?1", params![id])
            .map_err(|e| format!("delete_clip failed: {e}"))?;

        if let Some((blob, thumb)) = paths {
            Self::remove_unreferenced_blob_locked(&conn, blob.as_deref(), thumb.as_deref());
        }
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                cache.items.retain(|c| c.id != id);
            }
        }
        drop(conn);
        Ok(())
    }

    /// Removes a clip row from SQLite and hot cache while deferring blob/thumb disk deletion
    /// so the UI can offer an Apple-HIG Undo grace window without losing image/file assets.
    pub fn soft_remove_clip(&self, id: i64) -> Result<Option<ClipItem>, String> {
        let conn = self.conn.lock();
        let existing = Self::get_by_id_locked(&conn, id)?;
        if existing.is_some() {
            conn.execute("DELETE FROM clips WHERE id = ?1", params![id])
                .map_err(|e| format!("soft_remove_clip failed: {e}"))?;
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                cache.items.retain(|c| c.id != id);
            }
        }
        drop(conn);
        Ok(existing)
    }

    /// Restores a previously soft-removed clip with its original metadata, pin state, and timestamps.
    pub fn restore_clip(&self, item: &ClipItem) -> Result<ClipItem, String> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO clips (
                content_hash, kind, text_content, html_content, preview_text,
                blob_path, thumb_path, image_width, image_height, byte_size,
                source_app, source_title, pinned, collection, created_at, updated_at, use_count, paste_count, last_pasted_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5,
                ?6, ?7, ?8, ?9, ?10,
                ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19
            )
            ON CONFLICT(content_hash) DO UPDATE SET
                pinned = MAX(pinned, excluded.pinned),
                updated_at = MAX(updated_at, excluded.updated_at),
                use_count = MAX(use_count, excluded.use_count),
                paste_count = MAX(paste_count, excluded.paste_count),
                last_pasted_at = COALESCE(MAX(last_pasted_at, excluded.last_pasted_at), last_pasted_at, excluded.last_pasted_at)",
            params![
                item.content_hash,
                item.kind.as_str(),
                item.text_content,
                item.html_content,
                item.preview_text,
                item.blob_path,
                item.thumb_path,
                item.image_width,
                item.image_height,
                item.byte_size as i64,
                item.source_app,
                item.source_title,
                i64::from(item.pinned),
                item.collection,
                item.created_at,
                item.updated_at,
                item.use_count,
                item.paste_count,
                item.last_pasted_at,
            ],
        )
        .map_err(|e| format!("restore_clip failed: {e}"))?;

        let restored: ClipItem = conn
            .query_row(
                "SELECT id, content_hash, kind, text_content, html_content, preview_text,
                        blob_path, thumb_path, image_width, image_height, byte_size,
                        source_app, source_title, pinned, collection, created_at, updated_at, use_count, paste_count, last_pasted_at
                 FROM clips WHERE content_hash = ?1",
                params![item.content_hash],
                row_to_clip,
            )
            .map_err(|e| format!("restore_clip lookup failed: {e}"))?;
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                let hot = to_hot_item(restored.clone());
                if let Some(pos) = cache.items.iter().position(|c| c.id == hot.id) {
                    cache.items[pos] = hot;
                } else {
                    cache.items.push(hot);
                }
                cache.sort_items();
            }
        }
        drop(conn);
        Ok(restored)
    }

    /// Cleans up on-disk blob/thumb files once an Undo grace window expires without restore.
    pub fn finalize_deleted_blobs(&self, blob_path: Option<&str>, thumb_path: Option<&str>) {
        if blob_path.is_none() && thumb_path.is_none() {
            return;
        }
        let conn = self.conn.lock();
        Self::remove_unreferenced_blob_locked(&conn, blob_path, thumb_path);
    }

    pub fn clear_unpinned(&self) -> Result<usize, String> {
        let conn = self.conn.lock();
        let mut stmt = conn
            .prepare("SELECT blob_path, thumb_path FROM clips WHERE pinned = 0 AND (blob_path IS NOT NULL OR thumb_path IS NOT NULL)")
            .map_err(|e| format!("clear_unpinned prepare failed: {e}"))?;
        let blobs: Vec<(Option<String>, Option<String>)> = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(|e| format!("clear_unpinned query failed: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        let deleted = conn
            .execute("DELETE FROM clips WHERE pinned = 0", [])
            .map_err(|e| format!("clear_unpinned delete failed: {e}"))?;

        for (blob, thumb) in blobs {
            Self::remove_unreferenced_blob_locked(&conn, blob.as_deref(), thumb.as_deref());
        }
        {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                cache.items.retain(|c| c.pinned);
            }
        }
        drop(conn);
        Ok(deleted)
    }

    pub fn purge_expired(&self) -> Result<usize, String> {
        let ttl = self.ttl_ms.load(Ordering::Relaxed);
        if ttl <= 0 {
            return Ok(0);
        }
        self.purge_expired_at(now_millis(), ttl)
    }

    pub fn purge_expired_at(&self, now_ms: i64, ttl_ms: i64) -> Result<usize, String> {
        let cutoff = now_ms.saturating_sub(ttl_ms);
        let conn = self.conn.lock();
        let purged_ids = Self::purge_expired_locked(&conn, cutoff, None, None)?;

        let deleted = purged_ids.len();
        if deleted > 0 {
            let mut cache = self.hot_cache.write();
            if !cache.dirty {
                cache.items.retain(|c| !purged_ids.contains(&c.id));
            }
        }
        drop(conn);
        Ok(deleted)
    }

    fn purge_expired_locked(
        conn: &Connection,
        cutoff_ms: i64,
        protect_blob: Option<&str>,
        protect_thumb: Option<&str>,
    ) -> Result<Vec<i64>, String> {
        let mut stmt = conn
            .prepare(
                "SELECT id, blob_path, thumb_path FROM clips
                 WHERE pinned = 0 AND created_at < ?1",
            )
            .map_err(|e| format!("purge_expired prepare failed: {e}"))?;
        let victims: Vec<(i64, Option<String>, Option<String>)> = stmt
            .query_map(params![cutoff_ms], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| format!("purge_expired query failed: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        if victims.is_empty() {
            return Ok(Vec::new());
        }

        conn.execute(
            "DELETE FROM clips WHERE pinned = 0 AND created_at < ?1",
            params![cutoff_ms],
        )
        .map_err(|e| format!("purge_expired delete failed: {e}"))?;

        let mut ids = Vec::with_capacity(victims.len());
        for (id, blob, thumb) in victims {
            ids.push(id);
            let blob_to_rm = blob.as_deref().filter(|p| protect_blob != Some(*p));
            let thumb_to_rm = thumb.as_deref().filter(|p| protect_thumb != Some(*p));
            if blob_to_rm.is_some() || thumb_to_rm.is_some() {
                Self::remove_unreferenced_blob_locked(conn, blob_to_rm, thumb_to_rm);
            }
        }
        Ok(ids)
    }

    pub fn counts_and_blob_bytes(&self) -> Result<(usize, usize, u64), String> {
        let cutoff = self.effective_cutoff_ms(now_millis());
        let conn = self.read_conn.lock();
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clips WHERE pinned = 1 OR created_at >= ?1",
                params![cutoff],
                |r| r.get(0),
            )
            .map_err(|e| format!("count failed: {e}"))?;
        let pinned: i64 = conn
            .query_row("SELECT COUNT(*) FROM clips WHERE pinned = 1", [], |r| r.get(0))
            .map_err(|e| format!("pinned count failed: {e}"))?;
        drop(conn);

        let mut blob_bytes = 0u64;
        if let Ok(entries) = fs::read_dir(&self.blobs_dir) {
            for entry in entries.flatten() {
                if let Ok(meta) = entry.metadata() {
                    blob_bytes = blob_bytes.saturating_add(meta.len());
                }
            }
        }
        Ok((total as usize, pinned as usize, blob_bytes))
    }

    pub fn search(&self, q: &SearchQuery) -> Result<SearchResponse, String> {
        let started = Instant::now();
        let cutoff = self.effective_cutoff_ms(now_millis());
        let limit = q.limit.clamp(1, 500);
        let trimmed = q.query.trim();

        self.ensure_hot_cache_loaded(cutoff)?;

        let matches_filters = |item: &ClipItem| -> bool {
            if let Some(k) = q.kind {
                if item.kind != k {
                    return false;
                }
            }
            if q.pinned_only {
                if !item.pinned {
                    return false;
                }
            } else if !item.pinned && item.created_at < cutoff {
                return false;
            }
            if let Some(ref col) = q.collection {
                if item.collection.as_deref() != Some(col.as_str()) {
                    return false;
                }
            }
            true
        };

        // Fast path: empty query served directly from in-memory hot index (zero SQLite round-trip)
        if trimmed.is_empty() {
            let cache = self.hot_cache.read();
            let total_count = cache
                .items
                .iter()
                .filter(|c| c.pinned || c.created_at >= cutoff)
                .count();
            let items: Vec<ClipItem> = cache
                .items
                .iter()
                .filter(|c| matches_filters(c))
                .take(limit)
                .cloned()
                .collect();
            return Ok(SearchResponse {
                items,
                total_count,
                search_ms: started.elapsed().as_secs_f64() * 1000.0,
            });
        }

        // Stage 1: Use SQLite FTS5 trigram index when query has >= 3 chars (covers full text_content)
        let char_len = trimmed.chars().count();
        let mut candidates = if char_len >= 3 {
            let conn = self.read_conn.lock();
            Self::fts5_candidates_locked(
                &conn,
                trimmed,
                q.kind,
                q.pinned_only,
                q.collection.as_deref(),
                cutoff,
                400,
            )?
        } else {
            Vec::new()
        };

        let from_fts5 = !candidates.is_empty();

        // Stage 2: If query is < 3 chars OR FTS5 returned 0 (e.g. acronym fuzzy query like `cfgklip`),
        // pull bounded lightweight candidates directly from in-memory hot index (zero SQLite hit).
        let total_count = {
            let cache = self.hot_cache.read();
            if candidates.is_empty() {
                candidates = cache
                    .items
                    .iter()
                    .filter(|c| matches_filters(c))
                    .take(1500)
                    .cloned()
                    .collect();
            }
            cache
                .items
                .iter()
                .filter(|c| c.pinned || c.created_at >= cutoff)
                .count()
        };

        // Stage 3: Score & extract Unicode grapheme match indices using nucleo-matcher (Smith-Waterman)
        let mut matcher = Matcher::new(Config::DEFAULT);
        let pattern = Pattern::parse(trimmed, CaseMatching::Ignore, Normalization::Smart);
        let mut buf = Vec::new();
        let mut indices = Vec::new();
        let mut scored: Vec<ClipItem> = Vec::with_capacity(candidates.len().min(limit));

        for mut item in candidates {
            indices.clear();
            let hay_preview = utf32_grapheme_haystack(&item.preview_text, &mut buf);
            let preview_score = pattern.indices(hay_preview, &mut matcher, &mut indices);

            let best_score = if let Some(s) = preview_score {
                indices.sort_unstable();
                indices.dedup();
                item.match_indices = indices.clone();
                Some(s)
            } else {
                // Fallback match against bounded text snippet (when present) or source_app
                let mut alt_score = None;
                if let Some(ref snippet) = item.text_content {
                    let hay_full = utf32_grapheme_haystack(snippet, &mut buf);
                    if let Some(s) = pattern.score(hay_full, &mut matcher) {
                        alt_score = Some(s);
                    }
                }
                if alt_score.is_none() {
                    if let Some(ref app) = item.source_app {
                        let hay_app = utf32_grapheme_haystack(app, &mut buf);
                        if let Some(s) = pattern.score(hay_app, &mut matcher) {
                            alt_score = Some(s / 2);
                        }
                    }
                }
                if alt_score.is_none() && from_fts5 {
                    // FTS5 already proved a full-text match (e.g., past the 1024-char snippet)
                    alt_score = Some(1);
                }
                alt_score
            };

            if let Some(s) = best_score {
                // Strip bulky text_content from search list payload (keep tiny color values);
                // PreviewPane fetches full text_content on demand via get_clip(id).
                if item.kind != ClipKind::Color {
                    item.text_content = None;
                }
                item.score = s;
                scored.push(item);
            }
        }

        scored.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.pinned.cmp(&a.pinned))
                .then_with(|| b.updated_at.cmp(&a.updated_at))
        });
        scored.truncate(limit);

        Ok(SearchResponse {
            items: scored,
            total_count,
            search_ms: started.elapsed().as_secs_f64() * 1000.0,
        })
    }

    fn fts5_candidates_locked(
        conn: &Connection,
        query: &str,
        kind: Option<ClipKind>,
        pinned_only: bool,
        collection: Option<&str>,
        cutoff_ms: i64,
        limit: usize,
    ) -> Result<Vec<ClipItem>, String> {
        let escaped = query.replace('"', "\"\"");
        let fts_expr = format!("\"{escaped}\"");

        let mut sql = String::from(
            "SELECT c.id, c.content_hash, c.kind,
                    CASE WHEN c.kind = 'color' THEN c.text_content ELSE SUBSTR(c.text_content, 1, 1024) END,
                    NULL,
                    c.preview_text, c.blob_path, c.thumb_path, c.image_width, c.image_height,
                    c.byte_size, c.source_app, c.source_title, c.pinned, c.collection,
                    c.created_at, c.updated_at, c.use_count, c.paste_count, c.last_pasted_at
             FROM clips_fts f
             JOIN clips c ON c.id = f.rowid
             WHERE clips_fts MATCH ?1",
        );

        let mut dyn_params: Vec<rusqlite::types::Value> = vec![fts_expr.into()];
        if let Some(k) = kind {
            dyn_params.push(k.as_str().to_string().into());
            sql.push_str(&format!(" AND c.kind = ?{}", dyn_params.len()));
        }
        if pinned_only {
            sql.push_str(" AND c.pinned = 1");
        } else {
            dyn_params.push(cutoff_ms.into());
            sql.push_str(&format!(" AND (c.pinned = 1 OR c.created_at >= ?{})", dyn_params.len()));
        }
        if let Some(col) = collection {
            dyn_params.push(col.to_string().into());
            sql.push_str(&format!(" AND c.collection = ?{}", dyn_params.len()));
        }
        Self::query_clips_ordered(conn, sql, dyn_params, limit, "c.", "FTS5")
    }

    #[allow(dead_code)]
    fn list_filtered_locked(
        conn: &Connection,
        kind: Option<ClipKind>,
        pinned_only: bool,
        collection: Option<&str>,
        cutoff_ms: i64,
        limit: usize,
    ) -> Result<Vec<ClipItem>, String> {
        let mut sql = String::from(
            "SELECT id, content_hash, kind,
                    CASE WHEN kind = 'color' THEN text_content ELSE NULL END,
                    NULL,
                    preview_text, blob_path, thumb_path, image_width, image_height,
                    byte_size, source_app, source_title, pinned, collection,
                    created_at, updated_at, use_count, paste_count, last_pasted_at
             FROM clips",
        );

        let mut clauses: Vec<String> = Vec::new();
        let mut dyn_params: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(k) = kind {
            dyn_params.push(k.as_str().to_string().into());
            clauses.push(format!("kind = ?{}", dyn_params.len()));
        }
        if pinned_only {
            clauses.push("pinned = 1".to_string());
        } else {
            dyn_params.push(cutoff_ms.into());
            clauses.push(format!("(pinned = 1 OR created_at >= ?{})", dyn_params.len()));
        }
        if let Some(col) = collection {
            dyn_params.push(col.to_string().into());
            clauses.push(format!("collection = ?{}", dyn_params.len()));
        }
        if !clauses.is_empty() {
            sql.push_str(" WHERE ");
            sql.push_str(&clauses.join(" AND "));
        }
        Self::query_clips_ordered(conn, sql, dyn_params, limit, "", "list")
    }

    fn query_clips_ordered(
        conn: &Connection,
        mut sql: String,
        mut dyn_params: Vec<rusqlite::types::Value>,
        limit: usize,
        col_prefix: &str,
        label: &str,
    ) -> Result<Vec<ClipItem>, String> {
        dyn_params.push((limit as i64).into());
        sql.push_str(&format!(
            " ORDER BY {col_prefix}pinned DESC, {col_prefix}updated_at DESC LIMIT ?{}",
            dyn_params.len()
        ));

        let mut stmt = conn
            .prepare(&sql)
            .map_err(|e| format!("{label} prepare failed: {e}"))?;

        let rows = stmt
            .query_map(rusqlite::params_from_iter(dyn_params.iter()), row_to_clip)
            .map_err(|e| format!("{label} query failed: {e}"))?;

        Ok(rows.filter_map(Result::ok).collect())
    }

    fn get_by_id_locked(conn: &Connection, id: i64) -> Result<Option<ClipItem>, String> {
        conn.query_row(
            "SELECT id, content_hash, kind, text_content, html_content,
                    preview_text, blob_path, thumb_path, image_width, image_height,
                    byte_size, source_app, source_title, pinned, collection,
                    created_at, updated_at, use_count, paste_count, last_pasted_at
             FROM clips WHERE id = ?1",
            params![id],
            row_to_clip,
        )
        .optional()
        .map_err(|e| format!("get_by_id failed: {e}"))
    }

    fn prune_excess_locked(conn: &Connection, max_history_items: usize) -> Result<Vec<i64>, String> {
        let limit = max_history_items.max(50) as i64;
        let mut stmt = conn
            .prepare(
                "SELECT id, blob_path, thumb_path FROM clips
                 WHERE pinned = 0
                 ORDER BY updated_at DESC
                 LIMIT -1 OFFSET ?1",
            )
            .map_err(|e| format!("prune prepare failed: {e}"))?;

        let victims: Vec<(i64, Option<String>, Option<String>)> = stmt
            .query_map(params![limit], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| format!("prune query failed: {e}"))?
            .filter_map(Result::ok)
            .collect();
        drop(stmt);

        let mut pruned_ids = Vec::with_capacity(victims.len());
        for (id, blob, thumb) in victims {
            pruned_ids.push(id);
            let _ = conn.execute("DELETE FROM clips WHERE id = ?1", params![id]);
            Self::remove_unreferenced_blob_locked(conn, blob.as_deref(), thumb.as_deref());
        }
        Ok(pruned_ids)
    }

    fn remove_unreferenced_blob_locked(
        conn: &Connection,
        blob_path: Option<&str>,
        thumb_path: Option<&str>,
    ) {
        if let Some(bp) = blob_path {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM clips WHERE blob_path = ?1",
                    params![bp],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            if count == 0 {
                let _ = fs::remove_file(bp);
            }
        }
        if let Some(tp) = thumb_path {
            let count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM clips WHERE thumb_path = ?1",
                    params![tp],
                    |r| r.get(0),
                )
                .unwrap_or(1);
            if count == 0 {
                let _ = fs::remove_file(tp);
            }
        }
    }
}

fn row_to_clip(r: &rusqlite::Row<'_>) -> rusqlite::Result<ClipItem> {
    let kind_str: String = r.get(2)?;
    let pinned_int: i64 = r.get(13)?;
    Ok(ClipItem {
        id: r.get(0)?,
        content_hash: r.get(1)?,
        kind: ClipKind::from_str(&kind_str),
        text_content: r.get(3)?,
        html_content: r.get(4)?,
        preview_text: r.get(5)?,
        blob_path: r.get(6)?,
        thumb_path: r.get(7)?,
        image_width: r.get(8)?,
        image_height: r.get(9)?,
        byte_size: r.get::<_, i64>(10)? as usize,
        source_app: r.get(11)?,
        source_title: r.get(12)?,
        pinned: pinned_int != 0,
        collection: r.get(14)?,
        created_at: r.get(15)?,
        updated_at: r.get(16)?,
        use_count: r.get(17)?,
        paste_count: r.get(18)?,
        last_pasted_at: r.get(19)?,
        match_indices: Vec::new(),
        score: 0,
    })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Builds a `Utf32Str` strictly in UAX #29 Extended Grapheme Cluster coordinates.
/// Unlike `Utf32Str::new`, non-ASCII strings with ASCII base chars + combining marks
/// (e.g. `cafe\u{0301}`) stay in `Utf32Str::Unicode` instead of falling back to raw UTF-8 bytes.
fn utf32_grapheme_haystack<'a>(text: &'a str, buf: &'a mut Vec<char>) -> Utf32Str<'a> {
    if text.is_ascii() {
        Utf32Str::Ascii(text.as_bytes())
    } else {
        buf.clear();
        buf.extend(nucleo_matcher::chars::graphemes(text));
        Utf32Str::Unicode(buf.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::classifier::{classify_text, make_preview};

    fn make_text_clip(text: &str, app: &str) -> NewClip {
        let hash = blake3::hash(text.as_bytes()).to_hex().to_string();
        NewClip {
            content_hash: hash,
            kind: classify_text(text),
            text_content: Some(text.to_string()),
            html_content: None,
            preview_text: make_preview(text, 220),
            blob_path: None,
            thumb_path: None,
            image_width: None,
            image_height: None,
            byte_size: text.len(),
            source_app: Some(app.to_string()),
            source_title: None,
        }
    }

    #[test]
    fn deduplicates_and_preserves_pinned_on_clear() {
        let dir = std::env::temp_dir().join("klip_test_dedup");
        let store = Storage::open_in_memory(dir).unwrap();

        let c1 = store.upsert_clip(make_text_clip("hello world", "Code.exe"), 500).unwrap();
        let c1_dup = store.upsert_clip(make_text_clip("hello world", "Code.exe"), 500).unwrap();
        assert_eq!(c1.id, c1_dup.id);
        assert_eq!(c1_dup.use_count, 2);

        let c2 = store.upsert_clip(make_text_clip("pinned secret note", "Notepad.exe"), 500).unwrap();
        store.toggle_pin(c2.id).unwrap();

        let deleted = store.clear_unpinned().unwrap();
        assert_eq!(deleted, 1);
        let remaining = store
            .search(&SearchQuery {
                query: String::new(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(remaining.items.len(), 1);
        assert_eq!(remaining.items[0].id, c2.id);
    }

    #[test]
    fn benchmark_10000_items_fts5_and_thai_search() {
        let dir = std::env::temp_dir().join("klip_test_bench10k");
        let store = Storage::open_in_memory(dir).unwrap();

        // Bulk insert 10,000 realistic items inside a transaction for fast test setup
        {
            let conn = store.conn.lock();
            conn.execute_batch("BEGIN IMMEDIATE;").unwrap();
            let mut stmt = conn
                .prepare(
                    "INSERT INTO clips (
                        content_hash, kind, text_content, preview_text, byte_size,
                        source_app, pinned, created_at, updated_at, use_count
                    ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?7, 1)",
                )
                .unwrap();
            let base_ts = now_millis() - 10_000;
            for i in 0..10_000i64 {
                let text = if i == 4242 {
                    "รายงานผลทดสอบความเร็วภาษาไทย config_production_klip.json".to_string()
                } else {
                    format!("Clipboard entry #{i} sample payload https://example.com/item/{i}")
                };
                let hash = format!("h_{i}");
                let ts = base_ts + i;
                stmt.execute(params![hash, "text", &text, &text, text.len() as i64, "Code.exe", ts])
                    .unwrap();
            }
            conn.execute_batch("COMMIT;").unwrap();
        }

        // Thai substring search via FTS5 trigram + nucleo
        let res_thai = store
            .search(&SearchQuery {
                query: "ภาษาไทย".to_string(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(res_thai.items.len(), 1);
        assert!(res_thai.items[0].preview_text.contains("config_production_klip.json"));
        println!("10k Thai FTS5+nucleo search: {:.2} ms", res_thai.search_ms);
        assert!(res_thai.search_ms < 50.0, "Search took too long: {:.2} ms", res_thai.search_ms);

        // Code substring search
        let res_code = store
            .search(&SearchQuery {
                query: "production_klip".to_string(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(res_code.items.len(), 1);
        println!("10k Code FTS5+nucleo search: {:.2} ms", res_code.search_ms);
        assert!(res_code.search_ms < 50.0);
    }

    #[test]
    fn fixed_24h_ttl_purges_unpinned_keeps_pinned_cleans_fts_and_blobs() {
        let dir = std::env::temp_dir().join(format!("klip_test_ttl_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = Storage::open_in_memory(dir.clone()).unwrap();

        let now = now_millis();
        let expired_ts = now - UNPINNED_TTL_MS - 1_000; // 24h + 1s ago
        let fresh_ts = now - (UNPINNED_TTL_MS / 2); // 12h ago
        let old_pinned_ts = now - (UNPINNED_TTL_MS * 3); // 72h ago

        let blob_file = dir.join("expired_img.png");
        let thumb_file = dir.join("expired_img_thumb.png");
        fs::write(&blob_file, b"fake-png-bytes").unwrap();
        fs::write(&thumb_file, b"fake-thumb-bytes").unwrap();

        {
            let conn = store.conn.lock();
            // 1. Expired unpinned text (even if updated_at was touched recently, Fixed 24h uses created_at)
            conn.execute(
                "INSERT INTO clips (content_hash, kind, text_content, preview_text, byte_size, source_app, pinned, created_at, updated_at, use_count)
                 VALUES ('h_exp_txt', 'text', 'expired_secret_token_xyz', 'expired_secret_token_xyz', 24, 'Code.exe', 0, ?1, ?2, 5)",
                params![expired_ts, now],
            )
            .unwrap();
            // 2. Expired unpinned image with blob + thumb
            conn.execute(
                "INSERT INTO clips (content_hash, kind, text_content, preview_text, blob_path, thumb_path, byte_size, source_app, pinned, created_at, updated_at, use_count)
                 VALUES ('h_exp_img', 'image', NULL, 'Image 100x100', ?1, ?2, 14, 'SnippingTool.exe', 0, ?3, ?3, 1)",
                params![
                    blob_file.to_string_lossy().as_ref(),
                    thumb_file.to_string_lossy().as_ref(),
                    expired_ts
                ],
            )
            .unwrap();
            // 3. Fresh unpinned text (12h old)
            conn.execute(
                "INSERT INTO clips (content_hash, kind, text_content, preview_text, byte_size, source_app, pinned, created_at, updated_at, use_count)
                 VALUES ('h_fresh', 'text', 'fresh_item_keep_me', 'fresh_item_keep_me', 18, 'Code.exe', 0, ?1, ?1, 1)",
                params![fresh_ts],
            )
            .unwrap();
            // 4. Old pinned text (72h old) - MUST survive
            conn.execute(
                "INSERT INTO clips (content_hash, kind, text_content, preview_text, byte_size, source_app, pinned, created_at, updated_at, use_count)
                 VALUES ('h_pin', 'text', 'pinned_forever_keep_me', 'pinned_forever_keep_me', 22, 'Notepad.exe', 1, ?1, ?1, 1)",
                params![old_pinned_ts],
            )
            .unwrap();

            // Verify EXPLAIN QUERY PLAN uses composite index idx_clips_pinned_created (pinned=? AND created_at<?)
            let plan: String = conn
                .query_row(
                    "EXPLAIN QUERY PLAN DELETE FROM clips WHERE pinned = 0 AND created_at < ?1",
                    params![now - UNPINNED_TTL_MS],
                    |r| r.get::<_, String>(3),
                )
                .unwrap();
            assert!(
                plan.contains("idx_clips_pinned_created"),
                "Expected composite index usage in EQP, got: {plan}"
            );
        }

        // Passive expiration: search hides expired unpinned items even before active purge
        let passive = store
            .search(&SearchQuery {
                query: String::new(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(passive.items.len(), 2);
        assert_eq!(passive.total_count, 2);

        // Active expiration: purges 2 expired unpinned rows + cleans blobs + updates FTS5
        let deleted = store.purge_expired_at(now, UNPINNED_TTL_MS).unwrap();
        assert_eq!(deleted, 2);
        assert!(!blob_file.exists(), "Expired blob file should be deleted");
        assert!(!thumb_file.exists(), "Expired thumb file should be deleted");

        // FTS5 search for expired text must return 0
        let fts_expired = store
            .search(&SearchQuery {
                query: "expired_secret_token_xyz".to_string(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(fts_expired.items.len(), 0);

        // Pinned and fresh items remain intact
        let remaining = store
            .search(&SearchQuery {
                query: String::new(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(remaining.items.len(), 2);
        assert!(remaining.items.iter().any(|c| c.pinned && c.preview_text == "pinned_forever_keep_me"));
        assert!(remaining.items.iter().any(|c| !c.pinned && c.preview_text == "fresh_item_keep_me"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn search_highlight_aligns_on_thai_combining_marks_emoji_and_multiword_queries() {
        let dir = std::env::temp_dir().join("klip_test_highlight_grapheme");
        let _ = fs::remove_dir_all(&dir);
        let store = Storage::open_in_memory(dir.clone()).unwrap();

        let samples = [
            "| ถ้าได้ promt จาก sharpen แล้วให้ลงมือทำเลย",
            "ถ้าได้ promt จาก sharpen แล้วให้ลงมือทำเลย",
            "cafe\u{0301} promt",
            "👨‍👩‍👧‍👦 ถ้าได้ promt test",
        ];
        for s in samples {
            store.upsert_clip(make_text_clip(s, "Code.exe"), 500).unwrap();
        }

        // 1. Exact screenshot regression: searching "promt" after Thai combining marks (ถ้, ด้),
        //    decomposed Latin combining accent (e + U+0301), and ZWJ emoji must highlight ONLY "promt".
        let res = store
            .search(&SearchQuery {
                query: "promt".to_string(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(res.items.len(), 4);
        for item in &res.items {
            let spans = crate::ui::partition_highlight_spans(&item.preview_text, &item.match_indices, false);
            let highlighted: Vec<&str> = spans
                .iter()
                .filter_map(|&(seg, hi)| hi.then_some(seg))
                .collect();
            assert_eq!(
                highlighted,
                vec!["promt"],
                "Misaligned highlight for {:?} (indices={:?}, spans={:?})",
                item.preview_text,
                item.match_indices,
                spans
            );
            let rejoined: String = spans.iter().map(|&(seg, _)| seg).collect();
            assert_eq!(rejoined, item.preview_text);
        }

        // 2. Highlighting Thai words with combining marks keeps base + tone mark in one intact span.
        let res_thai = store
            .search(&SearchQuery {
                query: "ถ้าได้".to_string(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert!(!res_thai.items.is_empty());
        for item in &res_thai.items {
            let spans = crate::ui::partition_highlight_spans(&item.preview_text, &item.match_indices, false);
            let highlighted: Vec<&str> = spans
                .iter()
                .filter_map(|&(seg, hi)| hi.then_some(seg))
                .collect();
            assert_eq!(
                highlighted,
                vec!["ถ้าได้"],
                "Thai grapheme cluster split or drifted for {:?}: spans={:?}",
                item.preview_text,
                spans
            );
        }

        // 3. Multi-word query in reverse order of appearance must still produce sorted/deduped
        //    indices so binary_search highlights every matched term.
        let res_multi = store
            .search(&SearchQuery {
                query: "sharpen promt".to_string(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap();
        assert_eq!(res_multi.items.len(), 2);
        for item in &res_multi.items {
            assert!(
                item.match_indices.windows(2).all(|w| w[0] < w[1]),
                "match_indices must be strictly sorted and deduplicated: {:?}",
                item.match_indices
            );
            let spans = crate::ui::partition_highlight_spans(&item.preview_text, &item.match_indices, false);
            let highlighted: Vec<&str> = spans
                .iter()
                .filter_map(|&(seg, hi)| hi.then_some(seg))
                .collect();
            assert_eq!(
                highlighted,
                vec!["promt", "sharpen"],
                "Multi-word highlight failed for {:?}: spans={:?}",
                item.preview_text,
                spans
            );
        }

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mark_pasted_preserves_spatial_order() {
        let dir = std::env::temp_dir().join("klip_test_spatial_order");
        let store = Storage::open_in_memory(dir.clone()).unwrap();

        let a = store.upsert_clip(make_text_clip("item A", "Code.exe"), 500).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = store.upsert_clip(make_text_clip("item B", "Code.exe"), 500).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let c = store.upsert_clip(make_text_clip("item C", "Code.exe"), 500).unwrap();

        let before_ids: Vec<i64> = store
            .search(&SearchQuery {
                query: String::new(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap()
            .items
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(before_ids, vec![c.id, b.id, a.id]);

        store.mark_pasted(a.id).unwrap();
        let a_after = store.get_by_id(a.id).unwrap().unwrap();
        assert_eq!(a_after.paste_count, 1);
        assert!(a_after.last_pasted_at.is_some());
        assert_eq!(a_after.updated_at, a.updated_at);

        let after_ids: Vec<i64> = store
            .search(&SearchQuery {
                query: String::new(),
                kind: None,
                pinned_only: false,
                collection: None,
                limit: 50,
            })
            .unwrap()
            .items
            .iter()
            .map(|i| i.id)
            .collect();
        assert_eq!(after_ids, vec![c.id, b.id, a.id]);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn schema_migration_adds_paste_columns() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE clips (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                content_hash TEXT NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                text_content TEXT,
                html_content TEXT,
                preview_text TEXT NOT NULL,
                blob_path TEXT,
                thumb_path TEXT,
                image_width INTEGER,
                image_height INTEGER,
                byte_size INTEGER NOT NULL DEFAULT 0,
                source_app TEXT,
                source_title TEXT,
                pinned INTEGER NOT NULL DEFAULT 0,
                collection TEXT,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL,
                use_count INTEGER NOT NULL DEFAULT 1
            );
            INSERT INTO clips (content_hash, kind, preview_text, created_at, updated_at)
            VALUES ('legacy_hash', 'text', 'legacy', 1000, 1000);",
        )
        .unwrap();

        Storage::init_schema(&conn).unwrap();
        // Idempotent second run
        Storage::init_schema(&conn).unwrap();

        let row: (i64, Option<i64>) = conn
            .query_row(
                "SELECT paste_count, last_pasted_at FROM clips WHERE content_hash = 'legacy_hash'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap();
        assert_eq!(row, (0, None));
    }
}
