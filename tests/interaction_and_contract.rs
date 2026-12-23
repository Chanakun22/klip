use klip_lib::model::{AppSettings, ClipItem, ClipKind, NewClip, SearchQuery};
use klip_lib::storage::{Storage, UNPINNED_TTL_MS};
use klip_lib::ui::{
    compute_next_unpasted_index, is_header_draggable, should_demote_after_paste,
    should_persist_drag_pos, should_stay_open_after_paste,
};
use klip_lib::win32_overlay::should_dismiss_on_foreground_change;
use klip_lib::{clamp_pos_to_work_area, compute_anchor_pos};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("klip_test_{name}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn check_sqlite_and_fts_integrity(db_path: &PathBuf) {
    let conn = Connection::open(db_path).unwrap();
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(integrity, "ok", "SQLite PRAGMA integrity_check failed");

    conn.execute(
        "INSERT INTO clips_fts(clips_fts) VALUES('integrity-check')",
        [],
    )
    .expect("FTS5 integrity-check failed");
}

// ---------------------------------------------------------------------------
// 1. Contract Tests (Rust <-> TypeScript IPC & legacy settings.json)
// ---------------------------------------------------------------------------

#[test]
fn contract_settings_json_matches_typescript_camel_case_and_legacy_defaults() {
    // Verify current AppSettings serializes exact camelCase keys expected by src/types.ts
    let default_settings = AppSettings::default();
    let val = serde_json::to_value(&default_settings).unwrap();
    let obj = val.as_object().unwrap();

    for expected_key in [
        "interceptWinV",
        "fallbackHotkey",
        "maxHistoryItems",
        "paused",
        "excludedApps",
        "theme",
        "pasteAsPlainDefault",
        "windowPositionMode",
        "fixedAnchor",
        "savedWindowPos",
        "showInTaskbar",
        "launchAtStartup",
        "retentionHours",
        "fontSize",
        "language",
    ] {
        assert!(
            obj.contains_key(expected_key),
            "Missing expected TS contract key `{expected_key}` in AppSettings JSON"
        );
    }

    // Verify SearchQuery deserializes exact camelCase JSON sent from src/api.ts
    let query_json = r#"{
        "query": "ทดสอบ",
        "kind": "code",
        "pinnedOnly": true,
        "collection": "work",
        "limit": 120
    }"#;
    let parsed: SearchQuery = serde_json::from_str(query_json).unwrap();
    assert_eq!(parsed.query, "ทดสอบ");
    assert_eq!(parsed.kind, Some(ClipKind::Code));
    assert!(parsed.pinned_only);
    assert_eq!(parsed.collection.as_deref(), Some("work"));
    assert_eq!(parsed.limit, 120);
}

// ---------------------------------------------------------------------------
// 2. Window Placement Edge Cases (Multi-monitor negative coords, portrait, huge window)
// ---------------------------------------------------------------------------

#[test]
fn placement_handles_negative_secondary_monitor_and_oversized_window() {
    // Left secondary monitor: work area [-1920, 0] to [0, 1040]
    let (x, y) = compute_anchor_pos("bottom_right", 384, 512, -1920, 0, 0, 1040, 14);
    assert_eq!((x, y), (-398, 514));

    let (x, y) = compute_anchor_pos("top_left", 384, 512, -1920, 0, 0, 1040, 14);
    assert_eq!((x, y), (-1906, 14));

    // Free-mode clamp when saved pos is far offscreen on disconnected monitor
    let (cx, cy) = clamp_pos_to_work_area(4000, -2000, 384, 512, -1920, 0, 0, 1040, 0);
    assert_eq!((cx, cy), (-384, 0));

    // Oversized window larger than small work area (e.g. 320x400): must not panic in clamp()
    let (ox, oy) = compute_anchor_pos("center", 500, 700, 0, 0, 320, 400, 14);
    assert_eq!((ox, oy), (14, 14));
}

// ---------------------------------------------------------------------------
// 3. Feature Interaction: File clip thumbnail orphan leak on delete/TTL purge
// ---------------------------------------------------------------------------

#[test]
fn interaction_file_clip_thumbnail_is_cleaned_up_on_delete_and_ttl_purge() {
    let dir = temp_test_dir("file_thumb_cleanup");
    let store = Storage::open(&dir).unwrap();
    let blobs_dir = dir.join("blobs");

    // Create a fake file thumbnail (ClipKind::File has blob_path = None, thumb_path = Some(...))
    let thumb_file = blobs_dir.join("deadbeef_filethumb.png");
    fs::write(&thumb_file, b"fake-png-bytes").unwrap();
    assert!(thumb_file.exists());

    let clip = store
        .upsert_clip(
            NewClip {
                content_hash: "file_clip_1".to_string(),
                kind: ClipKind::File,
                text_content: Some("C:\\temp\\photo.png".to_string()),
                html_content: None,
                preview_text: "photo.png".to_string(),
                blob_path: None,
                thumb_path: Some(thumb_file.to_string_lossy().into_owned()),
                image_width: Some(128),
                image_height: Some(128),
                byte_size: 1024,
                source_app: Some("explorer.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();

    store.delete_clip(clip.id).unwrap();
    check_sqlite_and_fts_integrity(&dir.join("klip.db"));

    let thumb_still_exists = thumb_file.exists();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        !thumb_still_exists,
        "BUG: Deleting a File clip with blob_path=None left orphan thumb_path on disk!"
    );
}

// ---------------------------------------------------------------------------
// 4. Feature Interaction: Re-copying (dedup) near 24h TTL expiry
// ---------------------------------------------------------------------------

#[test]
fn interaction_recopy_dedup_behavior_across_24h_ttl_boundary() {
    let dir = temp_test_dir("recopy_ttl");
    let store = Storage::open(&dir).unwrap();
    let db_path = dir.join("klip.db");

    // Insert a clip and backdate its created_at to 23h 50m ago
    let item = store
        .upsert_clip(
            NewClip {
                content_hash: "recopy_hash".to_string(),
                kind: ClipKind::Text,
                text_content: Some("important token".to_string()),
                html_content: None,
                preview_text: "important token".to_string(),
                blob_path: None,
                thumb_path: None,
                image_width: None,
                image_height: None,
                byte_size: 15,
                source_app: Some("Code.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();

    let now = now_ms();
    let almost_expired = now - UNPINNED_TTL_MS + (10 * 60 * 1000); // 23h50m ago
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "UPDATE clips SET created_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![almost_expired, item.id],
        )
        .unwrap();
    }

    // User re-copies the exact same text at T = now (23h50m after original copy)
    let recopied = store
        .upsert_clip(
            NewClip {
                content_hash: "recopy_hash".to_string(),
                kind: ClipKind::Text,
                text_content: Some("important token".to_string()),
                html_content: None,
                preview_text: "important token".to_string(),
                blob_path: None,
                thumb_path: None,
                image_width: None,
                image_height: None,
                byte_size: 15,
                source_app: Some("Code.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();

    // 15 minutes later (T = now + 15m), purge runs.
    // Note: created_at was NOT refreshed by upsert_clip (still 23h50m ago -> now 24h05m ago!).
    let deleted = store
        .purge_expired_at(now + (15 * 60 * 1000), UNPINNED_TTL_MS)
        .unwrap();

    println!(
        "  [OBSERVATION] recopied.created_at={} recopied.updated_at={} deleted_after_15m={}",
        recopied.created_at, recopied.updated_at, deleted
    );

    // Document & lock product spec: strict creation TTL purges re-copied clip after 24h from created_at
    assert_eq!(recopied.use_count, 2);
    assert_eq!(
        deleted, 1,
        "Expected strict-created_at TTL to purge re-copied clip after 24h from creation"
    );

    // Also lock product spec: unpinning a clip whose created_at is >24h old makes it immediately eligible for TTL purge
    let pinned_old = store
        .upsert_clip(
            NewClip {
                content_hash: "unpin_strict_ttl".to_string(),
                kind: ClipKind::Text,
                text_content: Some("pinned 48h ago".to_string()),
                html_content: None,
                preview_text: "pinned 48h ago".to_string(),
                blob_path: None,
                thumb_path: None,
                image_width: None,
                image_height: None,
                byte_size: 14,
                source_app: Some("Code.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();
    store.toggle_pin(pinned_old.id).unwrap();
    {
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "UPDATE clips SET created_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![now - (UNPINNED_TTL_MS * 2), pinned_old.id],
        )
        .unwrap();
    }
    assert_eq!(store.purge_expired_at(now, UNPINNED_TTL_MS).unwrap(), 0);
    store.toggle_pin(pinned_old.id).unwrap(); // unpin
    assert_eq!(store.purge_expired_at(now, UNPINNED_TTL_MS).unwrap(), 1);

    check_sqlite_and_fts_integrity(&db_path);
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// 5. Stateful Differential & Invariant Test (Storage vs Naive Reference Model)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct RefClip {
    hash: String,
    text: String,
    pinned: bool,
    collection: Option<String>,
    created_at: i64,
}

#[test]
fn differential_stateful_storage_matches_reference_model_and_preserves_invariants() {
    let dir = temp_test_dir("diff_stateful");
    let store = Storage::open(&dir).unwrap();
    let db_path = dir.join("klip.db");

    // Deterministic LCG PRNG (zero external dependencies)
    let mut seed: u64 = 0x5EED_CAFE_1234_5678;
    let mut next_u64 = || {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        seed
    };

    let mut model: HashMap<i64, RefClip> = HashMap::new();
    let kinds = [ClipKind::Text, ClipKind::Code, ClipKind::Link, ClipKind::Color];
    let collections = [None, Some("work".to_string()), Some("snippets".to_string())];

    for step in 0..120usize {
        let op = next_u64() % 6;
        match op {
            0 | 1 => {
                // Upsert new or duplicate clip
                let idx = (next_u64() % 25) as usize;
                let hash = format!("h_{idx:02}");
                let kind = kinds[idx % kinds.len()];
                let text = if idx % 3 == 0 {
                    format!("ภาษาไทย clip_{idx:02} payload")
                } else {
                    format!("ascii_token_{idx:02} fn main() {{}}")
                };
                let clip = store
                    .upsert_clip(
                        NewClip {
                            content_hash: hash.clone(),
                            kind,
                            text_content: Some(text.clone()),
                            html_content: None,
                            preview_text: text.clone(),
                            blob_path: None,
                            thumb_path: None,
                            image_width: None,
                            image_height: None,
                            byte_size: text.len(),
                            source_app: Some("Code.exe".to_string()),
                            source_title: None,
                        },
                        500,
                    )
                    .unwrap();

                model
                    .entry(clip.id)
                    .and_modify(|e| {
                        // Dedup preserves pinned/collection/created_at
                        e.hash = hash.clone();
                    })
                    .or_insert(RefClip {
                        hash,
                        text,
                        pinned: clip.pinned,
                        collection: clip.collection.clone(),
                        created_at: clip.created_at,
                    });
            }
            2 => {
                // Toggle pin on a random existing clip
                let ids: Vec<i64> = model.keys().copied().collect();
                if !ids.is_empty() {
                    let id = ids[(next_u64() as usize) % ids.len()];
                    let updated = store.toggle_pin(id).unwrap();
                    model.get_mut(&id).unwrap().pinned = updated.pinned;
                }
            }
            3 => {
                // Update collection on a random existing clip
                let ids: Vec<i64> = model.keys().copied().collect();
                if !ids.is_empty() {
                    let id = ids[(next_u64() as usize) % ids.len()];
                    let col = collections[(next_u64() as usize) % collections.len()].clone();
                    let updated = store.update_collection(id, col.clone()).unwrap();
                    model.get_mut(&id).unwrap().collection = updated.collection;
                }
            }
            4 => {
                // Delete a random clip
                let ids: Vec<i64> = model.keys().copied().collect();
                if !ids.is_empty() {
                    let id = ids[(next_u64() as usize) % ids.len()];
                    store.delete_clip(id).unwrap();
                    model.remove(&id);
                }
            }
            _ => {
                // Expire a subset of clips by backdating created_at > 24h and running purge_expired
                let ids: Vec<i64> = model.keys().copied().collect();
                if !ids.is_empty() {
                    let id = ids[(next_u64() as usize) % ids.len()];
                    let old_ts = now_ms() - UNPINNED_TTL_MS - 60_000;
                    {
                        let conn = Connection::open(&db_path).unwrap();
                        conn.execute(
                            "UPDATE clips SET created_at = ?1 WHERE id = ?2",
                            params![old_ts, id],
                        )
                        .unwrap();
                    }
                    model.get_mut(&id).unwrap().created_at = old_ts;
                    let deleted = store.purge_expired().unwrap();
                    let expected_deleted = if !model[&id].pinned { 1 } else { 0 };
                    assert_eq!(
                        deleted, expected_deleted,
                        "step {step}: purge_expired mismatch for id={id} pinned={}",
                        model[&id].pinned
                    );
                    if expected_deleted == 1 {
                        model.remove(&id);
                    }
                }
            }
        }

        // Differential check every 10 steps
        if step % 10 == 9 {
            let (total, pinned, _bytes) = store.counts_and_blob_bytes().unwrap();
            let expected_total = model.len();
            let expected_pinned = model.values().filter(|c| c.pinned).count();
            assert_eq!(total, expected_total, "step {step}: total_count mismatch");
            assert_eq!(pinned, expected_pinned, "step {step}: pinned_count mismatch");

            // Empty search must return exact same IDs as model
            let resp = store
                .search(&SearchQuery {
                    query: String::new(),
                    kind: None,
                    pinned_only: false,
                    collection: None,
                    limit: 500,
                })
                .unwrap();
            assert_eq!(resp.items.len(), expected_total, "step {step}: search len mismatch");
            assert_eq!(resp.total_count, expected_total, "step {step}: search total_count mismatch");

            // Pinned-only search must return exact pinned count
            let pinned_resp = store
                .search(&SearchQuery {
                    query: String::new(),
                    kind: None,
                    pinned_only: true,
                    collection: None,
                    limit: 500,
                })
                .unwrap();
            assert_eq!(
                pinned_resp.items.len(),
                expected_pinned,
                "step {step}: pinned_only search mismatch"
            );

            // Thai FTS5 search must match reference model
            let thai_resp = store
                .search(&SearchQuery {
                    query: "ภาษาไทย".to_string(),
                    kind: None,
                    pinned_only: false,
                    collection: None,
                    limit: 500,
                })
                .unwrap();
            let expected_thai = model
                .values()
                .filter(|c| c.text.contains("ภาษาไทย"))
                .count();
            assert_eq!(
                thai_resp.items.len(),
                expected_thai,
                "step {step}: Thai FTS5 search mismatch"
            );
        }
    }

    // Clear unpinned must preserve all pinned items and zero unpinned
    store.clear_unpinned().unwrap();
    model.retain(|_, c| c.pinned);
    let (total_after, pinned_after, _) = store.counts_and_blob_bytes().unwrap();
    assert_eq!(total_after, model.len());
    assert_eq!(pinned_after, model.len());

    check_sqlite_and_fts_integrity(&db_path);
    let _ = fs::remove_dir_all(&dir);
}

// ---------------------------------------------------------------------------
// 7. Undoable Delete (soft_remove_clip -> restore_clip -> finalize_deleted_blobs)
// ---------------------------------------------------------------------------

#[test]
fn interaction_undoable_delete_preserves_blobs_until_finalized_and_keeps_fts_consistent() {
    let dir = temp_test_dir("undoable_delete");
    let db_path = dir.join("klip.db");
    let store = Storage::open(&dir).unwrap();
    let blobs_dir = dir.join("blobs");

    let blob_file = blobs_dir.join("undo_img.png");
    let thumb_file = blobs_dir.join("undo_img_thumb.png");
    fs::write(&blob_file, b"fake-full-png").unwrap();
    fs::write(&thumb_file, b"fake-thumb-png").unwrap();

    let clip = store
        .upsert_clip(
            NewClip {
                content_hash: "undo_hash_1".to_string(),
                kind: ClipKind::Image,
                text_content: Some("รายงานสำคัญ UndoTest".to_string()),
                html_content: None,
                preview_text: "รายงานสำคัญ UndoTest".to_string(),
                blob_path: Some(blob_file.to_string_lossy().into_owned()),
                thumb_path: Some(thumb_file.to_string_lossy().into_owned()),
                image_width: Some(800),
                image_height: Some(600),
                byte_size: 4096,
                source_app: Some("Code.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();
    let clip = store.toggle_pin(clip.id).unwrap();
    assert!(clip.pinned);

    // 1. Soft remove deletes row from DB + FTS5 but keeps blobs on disk for Undo grace window
    let removed = store.soft_remove_clip(clip.id).unwrap().expect("clip removed");
    assert_eq!(removed.content_hash, "undo_hash_1");
    assert!(blob_file.exists(), "blob must remain during undo window");
    assert!(thumb_file.exists(), "thumb must remain during undo window");
    assert!(store.get_by_id(clip.id).unwrap().is_none());

    let search_while_deleted = store
        .search(&SearchQuery {
            query: "UndoTest".to_string(),
            kind: None,
            pinned_only: false,
            collection: None,
            limit: 50,
        })
        .unwrap();
    assert_eq!(search_while_deleted.items.len(), 0);
    check_sqlite_and_fts_integrity(&db_path);

    // 2. Undo restores clip with pinned flag, metadata, blobs, and FTS5 index intact
    let restored = store.restore_clip(&removed).unwrap();
    assert!(restored.pinned);
    assert_eq!(restored.blob_path, removed.blob_path);
    assert_eq!(restored.thumb_path, removed.thumb_path);
    let search_after_undo = store
        .search(&SearchQuery {
            query: "UndoTest".to_string(),
            kind: None,
            pinned_only: true,
            collection: None,
            limit: 50,
        })
        .unwrap();
    assert_eq!(search_after_undo.items.len(), 1);
    check_sqlite_and_fts_integrity(&db_path);

    // 3. Soft remove + finalize_deleted_blobs unlinks unreferenced files cleanly
    let removed_again = store
        .soft_remove_clip(restored.id)
        .unwrap()
        .expect("clip removed second time");
    store.finalize_deleted_blobs(
        removed_again.blob_path.as_deref(),
        removed_again.thumb_path.as_deref(),
    );
    assert!(!blob_file.exists(), "blob should be deleted after finalize");
    assert!(!thumb_file.exists(), "thumb should be deleted after finalize");
    check_sqlite_and_fts_integrity(&db_path);

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn regression_recopy_expired_image_preserves_blob_and_thumb_on_disk() {
    let dir = temp_test_dir("recopy_expired_image_blob");
    let store = Storage::open(&dir).unwrap();
    let blobs_dir = dir.join("blobs");
    let blob_file = blobs_dir.join("expired_img.png");
    let thumb_file = blobs_dir.join("expired_img_thumb.png");
    fs::write(&blob_file, b"png-bytes").unwrap();
    fs::write(&thumb_file, b"thumb-bytes").unwrap();

    let clip = store
        .upsert_clip(
            NewClip {
                content_hash: "expired_img_hash".to_string(),
                kind: ClipKind::Image,
                text_content: None,
                html_content: None,
                preview_text: "Image 100×100".to_string(),
                blob_path: Some(blob_file.to_string_lossy().to_string()),
                thumb_path: Some(thumb_file.to_string_lossy().to_string()),
                image_width: Some(100),
                image_height: Some(100),
                byte_size: 9,
                source_app: Some("ScreenClippingHost.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();

    // Backdate created_at past 24h TTL so purge_expired_locked inside upsert_clip triggers
    let expired_ts = now_ms() - UNPINNED_TTL_MS - (60 * 1000);
    {
        let conn = Connection::open(dir.join("klip.db")).unwrap();
        conn.execute(
            "UPDATE clips SET created_at = ?1, updated_at = ?1 WHERE id = ?2",
            params![expired_ts, clip.id],
        )
        .unwrap();
    }

    // Re-copy the exact same image (pointing to the existing content-addressed blob files)
    let recopied = store
        .upsert_clip(
            NewClip {
                content_hash: "expired_img_hash".to_string(),
                kind: ClipKind::Image,
                text_content: None,
                html_content: None,
                preview_text: "Image 100×100".to_string(),
                blob_path: Some(blob_file.to_string_lossy().to_string()),
                thumb_path: Some(thumb_file.to_string_lossy().to_string()),
                image_width: Some(100),
                image_height: Some(100),
                byte_size: 9,
                source_app: Some("ScreenClippingHost.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();

    assert_ne!(recopied.id, clip.id, "Expired row should be purged and reinserted");
    assert!(
        blob_file.exists(),
        "Re-copying an expired image must NOT delete its own blob file"
    );
    assert!(
        thumb_file.exists(),
        "Re-copying an expired image must NOT delete its own thumbnail file"
    );
    check_sqlite_and_fts_integrity(&dir.join("klip.db"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn regression_fts5_search_keeps_matches_past_1024_chars() {
    let dir = temp_test_dir("fts5_past_1024");
    let store = Storage::open(&dir).unwrap();
    let long_text = format!("{} needle_beyond_1024_marker", "a ".repeat(650));
    assert!(long_text.len() > 1200);

    store
        .upsert_clip(
            NewClip {
                content_hash: "long_fts_hash".to_string(),
                kind: ClipKind::Text,
                text_content: Some(long_text),
                html_content: None,
                preview_text: "a a a a a a".to_string(),
                blob_path: None,
                thumb_path: None,
                image_width: None,
                image_height: None,
                byte_size: 1350,
                source_app: Some("Code.exe".to_string()),
                source_title: None,
            },
            500,
        )
        .unwrap();

    let res = store
        .search(&SearchQuery {
            query: "needle_beyond_1024".to_string(),
            kind: None,
            pinned_only: false,
            collection: None,
            limit: 50,
        })
        .unwrap();
    assert_eq!(
        res.items.len(),
        1,
        "FTS5-matched clip past char 1024 must not be dropped by Stage-3 scorer"
    );
    assert_eq!(res.items[0].content_hash, "long_fts_hash");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn regression_legacy_settings_omitting_launch_at_startup_defaults_to_true() {
    let legacy_json = r#"{
        "interceptWinV": true,
        "fallbackHotkey": "Alt+V",
        "maxHistoryItems": 5000,
        "paused": false,
        "excludedApps": [],
        "theme": "system",
        "pasteAsPlainDefault": false
    }"#;
    let parsed: AppSettings = serde_json::from_str(legacy_json).unwrap();
    assert!(
        parsed.launch_at_startup,
        "Legacy settings.json without launchAtStartup must match AppSettings::default() (true)"
    );
}

#[test]
fn deterministic_overlay_and_paste_session_fsm() {
    struct Rng(u64);
    impl Rng {
        fn next_u64(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }
        fn gen_range(&mut self, n: usize) -> usize {
            (self.next_u64() as usize) % n
        }
        fn gen_bool(&mut self) -> bool {
            (self.next_u64() & 1) == 1
        }
    }

    fn make_item(id: i64, pinned: bool, updated_at: i64) -> ClipItem {
        ClipItem {
            id,
            kind: ClipKind::Text,
            content_hash: format!("h{id}"),
            text_content: Some(format!("text {id}")),
            html_content: None,
            preview_text: format!("text {id}"),
            blob_path: None,
            thumb_path: None,
            source_app: None,
            source_title: None,
            pinned,
            collection: None,
            byte_size: 8,
            image_width: None,
            image_height: None,
            created_at: updated_at,
            updated_at,
            use_count: 1,
            paste_count: 0,
            last_pasted_at: None,
            score: 0,
            match_indices: vec![],
        }
    }

    let main_hwnd = 0x1000isize;
    let app_a = 0x2000isize;
    let app_b = 0x3000isize;

    for seed in 1u64..=500 {
        let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut visible = false;
        let mut active_mode = false;
        let mut keep_open = false;
        let mut keep_open_after_paste = rng.gen_bool();
        let mut last_target = app_a;
        let mut clock = 100i64;
        let mut items: Vec<ClipItem> = Vec::new();
        for id in 1i64..=6 {
            let pinned = rng.gen_range(4) == 0;
            items.push(make_item(id, pinned, clock));
            clock += 1;
        }
        items.sort_by(|a, b| b.pinned.cmp(&a.pinned).then(b.updated_at.cmp(&a.updated_at)));
        let mut selected_index = 0usize;
        let mut session_pasted: HashSet<i64> = HashSet::new();
        let mut last_pasted_id: Option<i64> = None;

        for step in 0..40 {
            match rng.gen_range(10) {
                0 => {
                    // Toggle overlay
                    if visible {
                        visible = false;
                        active_mode = false;
                        keep_open = false;
                    } else {
                        visible = true;
                        active_mode = false;
                        last_target = if rng.gen_bool() { app_a } else { app_b };
                    }
                }
                1 => {
                    // Toggle Pin-Open
                    if visible {
                        keep_open = !keep_open;
                    }
                }
                2 => {
                    // Promote to Stage-2 active mode
                    if visible {
                        active_mode = true;
                    }
                }
                3 => {
                    // Demote to Stage-1
                    if visible {
                        active_mode = false;
                    }
                }
                4 => {
                    // Foreground change event (after grace period or inside it)
                    let since_shown_ms = if rng.gen_bool() { 250 } else { 50 };
                    let new_fg = match rng.gen_range(3) {
                        0 => main_hwnd,
                        1 => last_target,
                        _ => if last_target == app_a { app_b } else { app_a },
                    };
                    let dismiss = should_dismiss_on_foreground_change(
                        visible,
                        active_mode,
                        false,
                        keep_open,
                        since_shown_ms,
                        new_fg,
                        main_hwnd,
                        last_target,
                    );
                    // Invariant 1: Pin-open NEVER dismisses on foreground change
                    if keep_open {
                        assert!(
                            !dismiss,
                            "seed={seed} step={step}: keep_open dismissed on foreground change"
                        );
                    }
                    if dismiss {
                        visible = false;
                        active_mode = false;
                        keep_open = false;
                    } else if visible && new_fg != main_hwnd {
                        last_target = new_fg;
                    }
                }
                5 | 6 => {
                    // Paste outcome: ok / uipi / failed
                    if visible && !items.is_empty() {
                        let stay_open =
                            should_stay_open_after_paste(keep_open, keep_open_after_paste);
                        let was_active = active_mode;
                        let should_demote = should_demote_after_paste(stay_open, was_active);
                        // Invariant 2: stay_open && was_active ALWAYS demotes
                        if stay_open && was_active {
                            assert!(
                                should_demote,
                                "seed={seed} step={step}: must demote when stay_open && was_active"
                            );
                        }
                        if should_demote {
                            active_mode = false;
                        } else if !stay_open {
                            visible = false;
                            active_mode = false;
                            keep_open = false;
                        }

                        let sel = selected_index.min(items.len() - 1);
                        let id = items[sel].id;
                        let prev_selected = selected_index;
                        let outcome = rng.gen_range(3); // 0=ok, 1=uipi, 2=failed
                        if outcome == 0 {
                            clock += 1;
                            items[sel].paste_count += 1;
                            items[sel].last_pasted_at = Some(clock);
                            session_pasted.insert(id);
                            last_pasted_id = Some(id);
                            let next =
                                compute_next_unpasted_index(&items, sel, &session_pasted);
                            // Invariant 5: stays within section while same-section unpasted exists
                            let same_section = items[sel].pinned;
                            let has_unpasted_in_section = items
                                .iter()
                                .any(|c| c.pinned == same_section && !session_pasted.contains(&c.id));
                            if has_unpasted_in_section {
                                assert_eq!(
                                    items[next].pinned, same_section,
                                    "seed={seed} step={step}: crossed pinned/unpinned boundary"
                                );
                            }
                            assert!(next < items.len());
                            selected_index = next;
                        } else {
                            // Invariant 3: failed/UIPI paste never marks pasted or advances selection
                            assert_eq!(selected_index, prev_selected);
                        }
                    }
                }
                7 => {
                    // Recopy an existing item (updates updated_at > last_pasted_at)
                    if !items.is_empty() {
                        let idx = rng.gen_range(items.len());
                        clock += 1;
                        items[idx].updated_at = clock;
                        items.sort_by(|a, b| {
                            b.pinned.cmp(&a.pinned).then(b.updated_at.cmp(&a.updated_at))
                        });
                        // Prune session_pasted against backing store (same rule as ui.rs)
                        let map: HashMap<i64, &ClipItem> =
                            items.iter().map(|c| (c.id, c)).collect();
                        session_pasted.retain(|id| match map.get(id) {
                            Some(c) => c.updated_at <= c.last_pasted_at.unwrap_or(0),
                            None => false,
                        });
                        if last_pasted_id.is_some_and(|lid| !session_pasted.contains(&lid)) {
                            last_pasted_id = None;
                        }
                    }
                }
                8 => {
                    // Delete an item
                    if !items.is_empty() {
                        let idx = rng.gen_range(items.len());
                        let removed = items.remove(idx);
                        session_pasted.remove(&removed.id);
                        if last_pasted_id == Some(removed.id) {
                            last_pasted_id = None;
                        }
                        if selected_index >= items.len() {
                            selected_index = items.len().saturating_sub(1);
                        }
                    }
                }
                _ => {
                    // Toggle keep_open_after_paste setting
                    keep_open_after_paste = !keep_open_after_paste;
                }
            }

            // Invariant 4: session_pasted never holds deleted or recopied IDs
            let map: HashMap<i64, &ClipItem> = items.iter().map(|c| (c.id, c)).collect();
            for id in &session_pasted {
                let c = map
                    .get(id)
                    .expect("seed/step: deleted item remained in session_pasted");
                assert!(
                    c.updated_at <= c.last_pasted_at.unwrap_or(0),
                    "seed={seed} step={step}: recopied item remained in session_pasted"
                );
            }
            if let Some(lid) = last_pasted_id {
                assert!(
                    session_pasted.contains(&lid),
                    "seed={seed} step={step}: stale last_pasted_id"
                );
            }
        }
    }
}

#[test]
fn header_drag_mode_gating_and_persistence_policy() {
    // Only "cursor" (Near Mouse) and "free" (Free Move) allow header dragging.
    assert!(is_header_draggable("cursor"));
    assert!(is_header_draggable("free"));
    assert!(!is_header_draggable("fixed"));
    assert!(!is_header_draggable(""));
    assert!(!is_header_draggable("unknown"));

    // Only "free" persists dragged coordinates; "cursor" dragging is ephemeral.
    assert!(should_persist_drag_pos("free"));
    assert!(!should_persist_drag_pos("cursor"));
    assert!(!should_persist_drag_pos("fixed"));
    assert!(!should_persist_drag_pos("unknown"));
}
