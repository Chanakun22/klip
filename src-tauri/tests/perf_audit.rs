use base64::Engine;
use klip_lib::model::{ClipKind, NewClip, SearchQuery};
use klip_lib::storage::Storage;
use rusqlite::{params, Connection};
use std::fs;
use std::io::Cursor;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Stats {
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

fn summarize(mut samples_ms: Vec<f64>) -> Stats {
    samples_ms.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let len = samples_ms.len();
    let pct = |p: f64| -> f64 {
        let idx = ((p / 100.0) * (len.saturating_sub(1) as f64)).round() as usize;
        samples_ms[idx.min(len - 1)]
    };
    Stats {
        p50: pct(50.0),
        p95: pct(95.0),
        p99: pct(99.0),
        max: *samples_ms.last().unwrap_or(&0.0),
    }
}

fn make_realistic_png(w: u32, h: u32) -> Vec<u8> {
    let mut img = image::RgbaImage::new(w, h);
    for (x, y, px) in img.enumerate_pixels_mut() {
        let r = ((x * 3 + y * 5) % 256) as u8;
        let g = ((x * 7 ^ y * 11) % 256) as u8;
        let b = ((x + y * 13) % 256) as u8;
        *px = image::Rgba([r, g, b, 255]);
    }
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).unwrap();
    out.into_inner()
}

fn build_realistic_corpus(dir: &PathBuf) -> (Storage, i64, i64) {
    let _ = fs::remove_dir_all(dir);
    fs::create_dir_all(dir).unwrap();
    let store = Storage::open(dir).unwrap();

    // Populate 200 realistic blob files on disk
    let blobs_dir = dir.join("blobs");
    let small_png = make_realistic_png(128, 128);
    for i in 0..200 {
        let p = blobs_dir.join(format!("blob_{i:04}_thumb.png"));
        fs::write(p, &small_png).unwrap();
    }

    // Bulk insert 5,000 realistic items directly into the disk WAL DB
    let db_path = dir.join("klip.db");
    let conn = Connection::open(&db_path).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL; BEGIN IMMEDIATE;")
        .unwrap();

    let mut stmt = conn
        .prepare(
            "INSERT INTO clips (
                content_hash, kind, text_content, html_content, preview_text,
                blob_path, thumb_path, image_width, image_height, byte_size,
                source_app, source_title, pinned, collection, created_at, updated_at, use_count
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, 1)",
        )
        .unwrap();

    let code_block_base = "pub fn process_clipboard_event(ctx: &Context, payload: &[u8]) -> Result<ClipItem, Error> {\n    let hash = blake3::hash(payload);\n    Ok(ClipItem::from_hash(hash))\n}\n";
    let html_block_base = "<div class=\"notion-page-block\"><p><span>Rich HTML clipboard payload with styles and attributes</span></p></div>\n";

    let mut small_id = 0i64;
    let mut huge_id = 0i64;

    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let base_ts = now_ms - (5_500 * 1000); // all 5,000 items within active 24h TTL window

    for i in 0..5_000i64 {
        let pinned = if i < 50 { 1i64 } else { 0i64 };
        let ts = base_ts + i * 1000;
        let hash = format!("hash_{i:06}");

        let (kind, text, html, preview, blob, thumb, w, h, byte_size, app) = if i == 2500 {
            let t = "รายงานผลทดสอบความเร็วภาษาไทย config_production_klip.json".to_string();
            (
                "text",
                Some(t.clone()),
                None,
                t.clone(),
                None,
                None,
                None,
                None,
                t.len() as i64,
                "Code.exe",
            )
        } else if i % 20 == 0 {
            // 5% images (250 items)
            let idx = (i / 20) % 200;
            let tp = blobs_dir
                .join(format!("blob_{idx:04}_thumb.png"))
                .to_string_lossy()
                .into_owned();
            (
                "image",
                None,
                None,
                "Image 1920×1080".to_string(),
                Some(tp.clone()),
                Some(tp),
                Some(1920i64),
                Some(1080i64),
                250_000i64,
                "ScreenClippingHost.exe",
            )
        } else if i % 10 == 1 {
            // 10% rich HTML (100KB HTML + 5KB text)
            let t = format!("Document #{i} summary: {}", "lorem ipsum dolor sit amet ".repeat(180));
            let h_str = html_block_base.repeat(900); // ~100 KB
            let prev = t.chars().take(200).collect::<String>();
            let sz = (t.len() + h_str.len()) as i64;
            (
                "text",
                Some(t),
                Some(h_str),
                prev,
                None,
                None,
                None,
                None,
                sz,
                "chrome.exe",
            )
        } else if i % 7 == 2 {
            // ~14% large code blocks (~35KB)
            let t = format!("// File #{i}\n{}", code_block_base.repeat(200));
            let prev = t.chars().take(200).collect::<String>();
            let sz = t.len() as i64;
            (
                "code",
                Some(t),
                None,
                prev,
                None,
                None,
                None,
                None,
                sz,
                "Code.exe",
            )
        } else {
            // Short text / link
            let t = format!("Clipboard item #{i} https://example.com/path/{i} ทดสอบข้อความ");
            let sz = t.len() as i64;
            (
                if i % 4 == 0 { "link" } else { "text" },
                Some(t.clone()),
                None,
                t,
                None,
                None,
                None,
                None,
                sz,
                "WindowsTerminal.exe",
            )
        };

        stmt.execute(params![
            hash,
            kind,
            text,
            html,
            preview,
            blob,
            thumb,
            w,
            h,
            byte_size,
            app,
            "Window Title",
            pinned,
            Option::<String>::None,
            ts,
            ts,
        ])
        .unwrap();

        let row_id = conn.last_insert_rowid();
        if i == 100 {
            small_id = row_id;
        }
        if i == 101 {
            // Replace with a 100KB text clip for touch_used write-amp test
            let huge_text = format!("// Huge clip\n{}", code_block_base.repeat(650)); // ~100KB
            conn.execute(
                "UPDATE clips SET text_content = ?1, byte_size = ?2 WHERE id = ?3",
                params![huge_text, huge_text.len() as i64, row_id],
            )
            .unwrap();
            huge_id = row_id;
        }
    }
    drop(stmt);
    conn.execute_batch("COMMIT;").unwrap();
    drop(conn);

    (store, small_id, huge_id)
}

fn print_eqp(conn: &Connection, label: &str, sql: &str) {
    println!("  [EQP] {label}:");
    let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, String>(3)?,
            ))
        })
        .unwrap();
    for row in rows.flatten() {
        println!("    id={} parent={} -> {}", row.0, row.1, row.2);
    }
}

#[test]
fn run_perf_audit_baseline() {
    let dir = std::env::temp_dir().join("klip_perf_audit_baseline");
    let t_setup = Instant::now();
    let (store, small_id, huge_id) = build_realistic_corpus(&dir);
    let store = Arc::new(store);
    println!(
        "\n=== KLIP PERF AUDIT (5,000 realistic disk-WAL items + 200 blobs) setup={:.1}ms ===",
        t_setup.elapsed().as_secs_f64() * 1000.0
    );

    // B1: EXPLAIN QUERY PLAN
    println!("\n--- B1: SQLite EXPLAIN QUERY PLAN ---");
    {
        let conn = Connection::open(dir.join("klip.db")).unwrap();
        print_eqp(
            &conn,
            "list_filtered (unfiltered + 24h TTL)",
            "SELECT id, preview_text FROM clips WHERE (pinned = 1 OR created_at >= 1000) ORDER BY pinned DESC, updated_at DESC LIMIT 300",
        );
        print_eqp(
            &conn,
            "list_filtered (kind='code' + 24h TTL)",
            "SELECT id, preview_text FROM clips WHERE kind = 'code' AND (pinned = 1 OR created_at >= 1000) ORDER BY pinned DESC, updated_at DESC LIMIT 300",
        );
        print_eqp(
            &conn,
            "list_filtered (pinned_only=1)",
            "SELECT id, preview_text FROM clips WHERE pinned = 1 ORDER BY pinned DESC, updated_at DESC LIMIT 300",
        );
        print_eqp(
            &conn,
            "fts5_candidates (Thai)",
            "SELECT c.id FROM clips_fts f JOIN clips c ON c.id = f.rowid WHERE clips_fts MATCH '\"ภาษาไทย\"' ORDER BY c.pinned DESC, c.updated_at DESC LIMIT 400",
        );
        print_eqp(
            &conn,
            "remove_unreferenced_blob",
            "SELECT COUNT(*) FROM clips WHERE blob_path = 'x'",
        );
        print_eqp(
            &conn,
            "prune_excess",
            "SELECT id, blob_path, thumb_path FROM clips WHERE pinned = 0 ORDER BY updated_at DESC LIMIT -1 OFFSET 5000",
        );
        print_eqp(&conn, "total_count", "SELECT COUNT(*) FROM clips");
    }

    // B2: search_clips + JSON IPC serialization
    println!("\n--- B2: search_clips Latency & JSON IPC Payload ---");
    let cases = vec![
        ("empty (klip-shown, limit=300)", "", None, false),
        ("<3 chars fallback ('co')", "co", None, false),
        ("FTS5 Thai hit ('ภาษาไทย')", "ภาษาไทย", None, false),
        ("FTS5 miss / acronym ('cfgklip')", "cfgklip", None, false),
        ("filter kind=code (empty)", "", Some(ClipKind::Code), false),
    ];

    for (label, q, kind, pinned_only) in cases {
        let mut search_times = Vec::with_capacity(20);
        let mut json_times = Vec::with_capacity(20);
        let mut payload_bytes = 0usize;
        let mut item_count = 0usize;

        for _ in 0..20 {
            let t0 = Instant::now();
            let resp = store
                .search(&SearchQuery {
                    query: q.to_string(),
                    kind,
                    pinned_only,
                    collection: None,
                    limit: 300,
                })
                .unwrap();
            let s_ms = t0.elapsed().as_secs_f64() * 1000.0;

            let t1 = Instant::now();
            let json = serde_json::to_vec(&resp).unwrap();
            let j_ms = t1.elapsed().as_secs_f64() * 1000.0;

            payload_bytes = json.len();
            item_count = resp.items.len();
            search_times.push(s_ms);
            json_times.push(j_ms);
        }

        let ss = summarize(search_times);
        let js = summarize(json_times);
        println!(
            "  {label:<34} | items={item_count:>3} | payload={:>7.2} MB | search p50={:>6.2}ms p95={:>6.2}ms max={:>6.2}ms | json p50={:>6.2}ms p95={:>6.2}ms",
            payload_bytes as f64 / (1024.0 * 1024.0),
            ss.p50,
            ss.p95,
            ss.max,
            js.p50,
            js.p95
        );
    }

    // B3: touch_used write amplification (small vs 100KB text)
    println!("\n--- B3: touch_used() FTS5 Trigger Write Amplification ---");
    for (label, id) in [("small (~70B clip)", small_id), ("huge (~100KB clip)", huge_id)] {
        let mut times = Vec::with_capacity(30);
        for _ in 0..30 {
            let t0 = Instant::now();
            store.touch_used(id).unwrap();
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
        }
        let st = summarize(times);
        println!(
            "  {label:<24} | p50={:>6.2}ms p95={:>6.2}ms p99={:>6.2}ms max={:>6.2}ms",
            st.p50, st.p95, st.p99, st.max
        );
    }

    // B4: counts_and_blob_bytes directory scan
    println!("\n--- B4: counts_and_blob_bytes() (200 blob files on disk) ---");
    {
        let mut times = Vec::with_capacity(30);
        let mut bytes = 0u64;
        for _ in 0..30 {
            let t0 = Instant::now();
            let (_tot, _pin, b) = store.counts_and_blob_bytes().unwrap();
            times.push(t0.elapsed().as_secs_f64() * 1000.0);
            bytes = b;
        }
        let st = summarize(times);
        println!(
            "  blobs_bytes={bytes} | p50={:>6.2}ms p95={:>6.2}ms max={:>6.2}ms",
            st.p50, st.p95, st.max
        );
    }

    // B5: Concurrent Lock Contention (Storage.conn Mutex)
    println!("\n--- B5: Concurrent Lock Contention (search vs upsert+touch_used) ---");
    {
        let writer_store = store.clone();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer_stop = stop.clone();

        let writer = thread::spawn(move || {
            let mut n = 0usize;
            while !writer_stop.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = writer_store.touch_used(huge_id);
                let text = format!("Concurrent clip #{n} {}", "payload ".repeat(500));
                let _ = writer_store.upsert_clip(
                    NewClip {
                        content_hash: format!("conc_{n}"),
                        kind: ClipKind::Text,
                        text_content: Some(text.clone()),
                        html_content: None,
                        preview_text: text.chars().take(120).collect(),
                        blob_path: None,
                        thumb_path: None,
                        image_width: None,
                        image_height: None,
                        byte_size: text.len(),
                        source_app: Some("chrome.exe".to_string()),
                        source_title: None,
                    },
                    5000,
                );
                n += 1;
            }
            n
        });

        let mut concurrent_search = Vec::with_capacity(30);
        for _ in 0..30 {
            let t0 = Instant::now();
            let _ = store
                .search(&SearchQuery {
                    query: String::new(),
                    kind: None,
                    pinned_only: false,
                    collection: None,
                    limit: 300,
                })
                .unwrap();
            concurrent_search.push(t0.elapsed().as_secs_f64() * 1000.0);
            thread::sleep(Duration::from_millis(5));
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let writes = writer.join().unwrap();
        let st = summarize(concurrent_search);
        println!(
            "  concurrent empty search (during {writes} writes) | p50={:>6.2}ms p95={:>6.2}ms p99={:>6.2}ms max={:>6.2}ms",
            st.p50, st.p95, st.p99, st.max
        );
    }

    // B6: Image Codec & Base64 IPC (1920x1080 PNG)
    println!("\n--- B6: Image Codec (OpenClipboard hold) & Base64 IPC (1920x1080) ---");
    {
        let png_1080p = make_realistic_png(1920, 1080);
        let t_save = Instant::now();
        let (_h, blob_path, _thumb, w, h) = store.save_image_blob(&png_1080p).unwrap();
        let save_ms = t_save.elapsed().as_secs_f64() * 1000.0;

        let t_dib = Instant::now();
        let img = image::load_from_memory(&png_1080p).unwrap();
        let mut bmp_buf = Cursor::new(Vec::new());
        img.write_to(&mut bmp_buf, image::ImageFormat::Bmp).unwrap();
        let dib_ms = t_dib.elapsed().as_secs_f64() * 1000.0;

        let t_b64 = Instant::now();
        let raw = fs::read(&blob_path).unwrap();
        let b64 = base64::engine::general_purpose::STANDARD.encode(&raw);
        let b64_ms = t_b64.elapsed().as_secs_f64() * 1000.0;

        println!(
            "  1080p PNG ({w}x{h}, {:.2} MB) | save_image_blob={:.2}ms | paste PNG->BMP={:.2}ms | get_blob_data_url(base64)={:.2}ms (len={:.2} MB)",
            png_1080p.len() as f64 / (1024.0 * 1024.0),
            save_ms,
            dib_ms,
            b64_ms,
            b64.len() as f64 / (1024.0 * 1024.0)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
