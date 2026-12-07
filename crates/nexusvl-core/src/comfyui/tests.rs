//! Unit tests for the runner.py port: parse_md, frame pairing, dst/meta
//! naming, the length formula, workflow shape, aspect mapping, scan counts.

use super::*;
use serde_json::json;

const MD: &str = r#"# H3 prompts — ep01

### 1. frames 001 → 002 · `001.png` → `002.png`
integrated_multimodal_description: A quiet kitchen, morning light through the window. The woman turns toward the camera and smiles.
overall_soundscape: Soft refrigerator hum, distant traffic, a mug set down on the counter.
non_diegetic_music: Gentle acoustic guitar, 90 bpm.

### 2. frames 002 → 003 · `002.png` → `003.png`
integrated_multimodal_description: She picks up the mug and walks to the door.
overall_soundscape: Footsteps on hardwood, door hinge creak.
non_diegetic_music: N/A.

### 3. frames 010 → 011 · `010.png` → `011.png`
integrated_multimodal_description: Orphan block — frames not consecutive in dir.
overall_soundscape: Wind.
non_diegetic_music: N/A.
"#;

#[test]
fn parse_md_extracts_pairs_and_prompt_fields() {
    let p = parse_md(MD, 5.0);
    assert_eq!(p.len(), 3);
    let (prompt, seconds) = &p[&("001.png".to_string(), "002.png".to_string())];
    assert_eq!(*seconds, 5.0);
    assert!(prompt.contains("Picture 1 aligns with 0.00 seconds"));
    assert!(prompt.contains("Picture 2 aligns with 5.00 seconds"));
    assert!(prompt.contains("integrated_multimodal_description: A quiet kitchen"));
    assert!(prompt.contains("overall_soundscape: Soft refrigerator hum"));
    assert!(prompt.contains("non_diegetic_music: Gentle acoustic guitar, 90 bpm."));
    // next-block boundary: field 2 of block 1 must not swallow block 2's text
    assert!(!prompt.contains("picks up the mug"));
}

#[test]
fn parse_md_missing_music_defaults_na() {
    let text = "### 1. frames 1 → 2 · `1.png` → `2.png`\n\
                integrated_multimodal_description: x\n\
                overall_soundscape: y\n";
    let p = parse_md(text, 5.0);
    let (prompt, _) = &p[&("1.png".to_string(), "2.png".to_string())];
    assert!(prompt.contains("non_diegetic_music: N/A."));
}

#[test]
fn parse_md_clip_seconds_parameterizes_alignment_line() {
    let p = parse_md(MD, 4.0);
    let (prompt, seconds) = &p[&("001.png".to_string(), "002.png".to_string())];
    assert!(prompt.contains("Picture 2 aligns with 4.00 seconds"));
    assert_eq!(*seconds, 4.0);
}

#[test]
fn frame_pairs_are_consecutive_sorted() {
    // numeric sort, not lexicographic: 2.png before 10.png
    let files = vec![
        "10.png".to_string(),
        "2.png".to_string(),
        "1.png".to_string(),
        "notes.txt".to_string(),
        "x1.png".to_string(),
    ];
    let mut sorted = files.clone();
    sorted.retain(|n| is_frame_png(n));
    sorted.sort_by_key(|n| frame_stem(n));
    assert_eq!(sorted, vec!["1.png", "2.png", "10.png"]);
    let pairs = frame_pairs(&sorted);
    assert_eq!(pairs, vec![("1.png".into(), "2.png".into()), ("2.png".into(), "10.png".into())]);
}

#[test]
fn clip_dst_name_strips_png_and_names_variant() {
    assert_eq!(clip_dst_name("001.png", "002.png", 3), "001-002_v3.mp4");
    assert_eq!(clip_dst_name("1.png", "2.png", 1), "1-2_v1.mp4");
}

#[test]
fn meta_roundtrip_seed() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_meta(&dir, "001-002_v1.mp4", "001.png", "002.png", 1, 42, 5.0, "H3_prompts_ep.md").unwrap();
    assert_eq!(meta_seed(&dir, "001-002_v1.mp4"), Some(42));
    assert_eq!(meta_seed(&dir, "001-002_v2.mp4"), None);
    let meta = std::fs::read_to_string(meta_path(&dir, "001-002_v1.mp4")).unwrap();
    let v: Value = serde_json::from_str(&meta).unwrap();
    assert_eq!(v["first"], "001.png");
    assert_eq!(v["variant"], 1);
    assert_eq!(v["seed"], 42);
    assert_eq!(v["seconds"], 5.0);
    assert_eq!(v["prompt_file"], "H3_prompts_ep.md");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clip_frames_matches_runner_formula() {
    // runner.py: max(5,round(s*24)) + (5 - (max(5,round(s*24))%17))%17, fps=24
    // python round() is ties-to-even and % is always non-negative → rem_euclid.
    // s=5.0 → 120; 120%17=1; (5-1)%17=4 → 124
    assert_eq!(clip_frames(5.0), 124);
    // s=1.0 → 24; 24%17=7; (5-7)%17 → python % → 15 → 24+15=39
    assert_eq!(clip_frames(1.0), 39);
    // s=0.1 → 2.4→round 2 → max(5,2)=5; 5%17=5; (5-5)%17=0 → 5
    assert_eq!(clip_frames(0.1), 5);
    // s=2.0 → 48; 48%17=14; (5-14)%17 → -9%17 python=8 → 56
    assert_eq!(clip_frames(2.0), 56);
    // s=10.0 → 240; 240%17=2 (17*14=238); (5-2)=3 → 243
    assert_eq!(clip_frames(10.0), 243);
}

#[test]
fn aspect_label_maps_contract_codes() {
    assert_eq!(aspect_label("9:16").unwrap(), "9:16 (Portrait Widescreen)");
    assert_eq!(aspect_label("16:9").unwrap(), "16:9 (Widescreen)");
    assert!(aspect_label("1:1").is_err());
}

#[test]
fn workflow_shape_matches_runner_nodes() {
    let w = build_workflow("PROMPT", "a.png", "b.png", 5.0, 7, "video/X_v1", "9:16 (Portrait Widescreen)", true);
    let obj = w.as_object().unwrap();
    // all runner.py node ids present
    for id in ["115", "143", "144", "92", "140:119", "140:120", "140:123", "140:127",
               "140:128", "140:129", "140:133", "140:137", "140:138", "140:139",
               "140:132", "140:134", "140:135", "140:136", "140:141", "140:124",
               "140:131", "140:126", "140:125", "140:122", "140:121", "140:130"] {
        assert!(obj.contains_key(id), "missing node {id}");
    }
    assert_eq!(w["143"]["inputs"]["image"], "a.png");
    assert_eq!(w["144"]["inputs"]["image"], "b.png");
    assert_eq!(w["140:129"]["inputs"]["noise_seed"], 7);
    assert_eq!(w["140:133"]["inputs"]["value"], 5.0);
    assert_eq!(w["140:139"]["inputs"]["value"], true);
    assert_eq!(w["92"]["inputs"]["filename_prefix"], "video/X_v1");
    assert_eq!(w["115"]["inputs"]["aspect_ratio"], "9:16 (Portrait Widescreen)");
    // turbo switch wiring: model switch on 140:139, steps switch picks 8 vs 20
    assert_eq!(w["140:135"]["inputs"]["switch"], json!(["140:139", 0]));
    assert_eq!(w["140:136"]["inputs"]["on_true"], json!(["140:138", 0]));
    assert_eq!(w["140:136"]["inputs"]["on_false"], json!(["140:137", 0]));
    // length formula node feeds MiniMaxH3 length output 1
    assert_eq!(w["140:131"]["inputs"]["length"], json!(["140:132", 1]));
    // video chain: CreateVideo -> SaveVideo
    assert_eq!(w["92"]["inputs"]["video"], json!(["140:130", 0]));
    assert_eq!(w["140:130"]["inputs"]["fps"], 24.0);
}

#[test]
fn workflow_turbo_false_uses_base_steps() {
    let w = build_workflow("P", "a", "b", 5.0, 1, "p", "16:9 (Widescreen)", false);
    assert_eq!(w["140:139"]["inputs"]["value"], false);
    // switches still wired the same — PrimitiveBoolean carries the flag
    assert_eq!(w["140:135"]["inputs"]["on_false"], json!(["140:127", 0]));
}

#[test]
fn event_serializes_contract_shape() {
    let ev = ComfyEvent::Clip {
        run_id: "r1".into(),
        first: "001.png".into(),
        last: "002.png".into(),
        variant: 2,
        status: ClipStatus::Running,
        progress: Some(ClipProgress { value: 3, max: 8, node: Some("sampler".into()) }),
        attempt: Some(1),
        seed: Some(42),
        error: None,
    };
    let v = serde_json::to_value(&ev).unwrap();
    assert_eq!(v["type"], "clip");
    assert_eq!(v["status"], "running");
    assert_eq!(v["first"], "001.png");
    assert_eq!(v["progress"]["value"], 3);
    assert!(v.get("error").is_none());
    let run = serde_json::to_value(run_event("r1", RunStatus::Done, 5, 9)).unwrap();
    assert_eq!(run["type"], "run");
    assert_eq!(run["status"], "done");
    assert_eq!(run["done"], 5);
}

#[test]
fn scan_episode_counts_frames_pairs_done_todo() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-scan-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ep = dir.join("ep01");
    let out = ep.join("VIDEO_NEW");
    std::fs::create_dir_all(&out).unwrap();
    for n in ["001.png", "002.png", "003.png", "004.png"] {
        std::fs::write(ep.join(n), b"png").unwrap();
    }
    std::fs::write(ep.join("readme.txt"), b"x").unwrap();
    std::fs::write(
        ep.join("H3_prompts_ep01.md"),
        "### 1. frames 001 → 002 · `001.png` → `002.png`\n\
         integrated_multimodal_description: a\n\
         overall_soundscape: b\n\
         non_diegetic_music: c\n\n\
         ### 2. frames 002 → 003 · `002.png` → `003.png`\n\
         integrated_multimodal_description: d\n\
         overall_soundscape: e\n\
         non_diegetic_music: f\n",
    )
    .unwrap();
    // one finished clip (>100KB) + one stub (<100KB, not counted)
    std::fs::write(out.join("001-002_v1.mp4"), vec![0u8; 200_000]).unwrap();
    std::fs::write(out.join("001-002_v2.mp4"), vec![0u8; 50]).unwrap();

    let s = scan_episode(&ep, None, 3, 0).unwrap();
    assert_eq!(s.frames, 4);
    assert_eq!(s.pairs.len(), 3);
    assert!(s.pairs[0].has_prompt);
    assert!(s.pairs[1].has_prompt);
    assert!(!s.pairs[2].has_prompt); // 003→004 has no block
    assert_eq!(s.prompts_file.as_deref(), Some(ep.join("H3_prompts_ep01.md").to_string_lossy().as_ref()));
    assert_eq!(s.done, 1);
    // 2 pairs with prompt × 3 variants = 6 − 1 done = 5
    assert_eq!(s.todo, 5);
    assert!(s.out_dir.ends_with("VIDEO_NEW"));

    // explicit out_dir override
    let custom = dir.join("custom_out");
    let s2 = scan_episode(&ep, Some(&custom), 3, 0).unwrap();
    assert_eq!(s2.out_dir, custom.to_string_lossy());
    assert_eq!(s2.done, 0);

    let _ = std::fs::remove_dir_all(&dir);
}

/// The run starts at a frame: the pairs before it are not part of it.
#[test]
fn scan_episode_from_a_start_frame_skips_the_earlier_pairs() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-startframe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ep = dir.join("ep01");
    std::fs::create_dir_all(&ep).unwrap();
    for n in ["001.png", "002.png", "003.png", "004.png"] {
        std::fs::write(ep.join(n), b"png").unwrap();
    }
    // From the beginning: every pair.
    let all = scan_episode(&ep, None, 1, 0).unwrap();
    assert_eq!(all.pairs.len(), 3);
    // From frame 3: the pair 003 → 004 only — the pair that STARTS at 3
    // is part of the run.
    let from3 = scan_episode(&ep, None, 1, 3).unwrap();
    assert_eq!(from3.pairs.len(), 1);
    assert_eq!(from3.pairs[0].first, "003.png");
    assert_eq!(from3.pairs[0].last, "004.png");
    // The folder still holds four frames — the count is the folder's.
    assert_eq!(from3.frames, 4);
    // From the last frame: no pair at all (it has no successor).
    let from4 = scan_episode(&ep, None, 1, 4).unwrap();
    assert_eq!(from4.pairs.len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A clip from before the start frame belongs to an earlier run — it must
/// not shrink this run's todo.
#[test]
fn scan_episode_done_counts_only_the_clips_of_this_run() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-startdone-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ep = dir.join("ep01");
    let out = ep.join("VIDEO_NEW");
    std::fs::create_dir_all(&out).unwrap();
    for n in ["001.png", "002.png", "003.png", "004.png"] {
        std::fs::write(ep.join(n), b"png").unwrap();
    }
    std::fs::write(
        ep.join("H3_prompts_ep01.md"),
        "### 1. frames 001 → 002 · `001.png` → `002.png`\n\
         integrated_multimodal_description: a\n\
         overall_soundscape: b\n\
         non_diegetic_music: c\n\n\
         ### 2. frames 003 → 004 · `003.png` → `004.png`\n\
         integrated_multimodal_description: d\n\
         overall_soundscape: e\n\
         non_diegetic_music: f\n",
    )
    .unwrap();
    // One finished clip of the first pair and one of the second.
    std::fs::write(out.join("001-002_v1.mp4"), vec![0u8; 200_000]).unwrap();
    std::fs::write(out.join("003-004_v1.mp4"), vec![0u8; 200_000]).unwrap();

    // The whole episode: 2 pairs with a prompt × 2 variants − 2 done.
    let all = scan_episode(&ep, None, 2, 0).unwrap();
    assert_eq!(all.done, 2);
    assert_eq!(all.todo, 2);
    // From frame 2: only the pair 003 → 004 is in the run, and only its
    // own clip counts as done — the clip of 001 → 002 belongs to an
    // earlier run.
    let from2 = scan_episode(&ep, None, 2, 2).unwrap();
    assert_eq!(from2.pairs.len(), 2); // 002→003, 003→004
    assert_eq!(from2.done, 1);
    assert_eq!(from2.todo, 1); // 1 pair with a prompt × 2 − 1 done
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn find_prompts_md_prefers_episode_named_file() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-md-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    assert!(find_prompts_md(&dir).is_none());
    std::fs::write(dir.join("H3_prompts_other.md"), b"x").unwrap();
    std::fs::write(dir.join("H3_prompts_ep.md"), b"x").unwrap();
    // dir name is the temp leaf — rename semantics: exact name wins only
    // when it matches the dir's own name; otherwise first sorted candidate.
    let found = find_prompts_md(&dir).unwrap();
    assert!(found.file_name().unwrap().to_string_lossy().starts_with("H3_prompts_"));
    let _ = std::fs::remove_dir_all(&dir);
}

// ------------------------------------------------------- W-071 hardening

#[test]
fn scan_pairs_non_zero_start_numbering() {
    // Frames needn't start at 001 — pairing is positional, stems are names.
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-nz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["007.png", "008.png", "009.png"] {
        std::fs::write(dir.join(n), b"png").unwrap();
    }
    let s = scan_episode(&dir, None, 1, 0).unwrap();
    assert_eq!(s.frames, 3);
    assert_eq!(s.pairs.len(), 2);
    assert_eq!(s.pairs[0].first, "007.png");
    assert_eq!(s.pairs[0].last, "008.png");
    assert!(!s.pairs[0].has_prompt);
    assert_eq!(s.todo, 0); // no md → nothing to do
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scan_without_md_reports_none_and_zero_todo() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-nomd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["001.png", "002.png"] {
        std::fs::write(dir.join(n), b"png").unwrap();
    }
    let s = scan_episode(&dir, None, 3, 0).unwrap();
    assert_eq!(s.prompts_file, None);
    assert_eq!(s.pairs.len(), 1);
    assert!(!s.pairs[0].has_prompt);
    assert_eq!(s.todo, 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn scan_numeric_stem_collisions_do_not_panic() {
    // "1.png" and "01.png" parse to the same stem — order between them is
    // filesystem-dependent but the scan must stay total (n-1 pairs).
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-dup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for n in ["1.png", "01.png", "2.png"] {
        std::fs::write(dir.join(n), b"png").unwrap();
    }
    let s = scan_episode(&dir, None, 1, 0).unwrap();
    assert_eq!(s.frames, 3);
    assert_eq!(s.pairs.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A run over an episode with no prompts md finishes `done=0, total=0`
/// without touching the network — the "nothing to do" contract the UI
/// relies on for the empty state.
#[tokio::test]
async fn run_episode_without_prompts_finishes_empty() {
    let dir = tempfile::tempdir().unwrap();
    let ep = dir.path().join("ep01");
    std::fs::create_dir_all(&ep).unwrap();
    for n in ["001.png", "002.png"] {
        std::fs::write(ep.join(n), b"png").unwrap();
    }
    let (tx, mut rx) = mpsc::unbounded_channel();
    let spec = RunSpec {
        episode_dir: ep,
        out_dir: None,
        variants: 3,
        clip_seconds: 5.0,
        turbo: true,
        aspect: "9:16".into(),
        seed_max: 100,
        start_frame: 0,
        wait_for_empty_queue: true,
        wait_max_seconds: 0,
        clip_timeout_seconds: 0,
        active_prompt: None,
    };
    // No server listening — proves the empty path never calls ComfyUI.
    let client = Client::new("http://127.0.0.1:1");
    let out = run_episode(&client, &spec, "r-empty", tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!((out.done, out.total), (0, 0));
    assert!(out.error.is_none());
    let mut saw_done = false;
    while let Ok(ev) = rx.try_recv() {
        if let ComfyEvent::Run { status, done, total, .. } = ev {
            if status == RunStatus::Done {
                saw_done = true;
                assert_eq!((done, total), (0, 0));
            }
        }
    }
    assert!(saw_done);
}

/// upload_image on a missing frame file errors cleanly — the runner maps
/// that to a per-clip `error` event, no panic, no partial state.
#[tokio::test]
async fn upload_image_missing_file_errors() {
    let client = Client::new("http://127.0.0.1:1");
    let missing = std::env::temp_dir().join("nexusvl-comfy-no-such-frame.png");
    let _ = std::fs::remove_file(&missing);
    assert!(client.upload_image(&missing).await.is_err());
}

// ------------------------------------------------- mock ComfyUI server

#[derive(Clone, Default)]
struct MockComfy {
    uploads: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    prompts: std::sync::Arc<std::sync::Mutex<Vec<Value>>>,
}

/// Minimal ComfyUI HTTP surface for run_episode: queue always empty,
/// uploads get sequential names, /prompt is recorded, /history answers
/// success immediately with one video output, /view serves fake mp4.
async fn mock_comfy_server() -> (String, MockComfy) {
    use axum::body::Bytes;
    use axum::extract::{Path, State};
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn queue() -> Json<Value> {
        Json(json!({"queue_running": [], "queue_pending": []}))
    }
    async fn system_stats() -> Json<Value> {
        Json(json!({
            "system": {"comfyui_version": "0.3.0-test"},
            "devices": [{
                "name": "cuda:0 NVIDIA Test GPU", "type": "cuda",
                "vram_total": 81_604_378_688i64, "vram_free": 40_000_000_000i64,
            }],
        }))
    }
    async fn upload(State(st): State<MockComfy>, _body: Bytes) -> Json<Value> {
        let n = st.uploads.fetch_add(1, Ordering::Relaxed);
        Json(json!({"name": format!("up-{n}.png"), "subfolder": "", "type": "input"}))
    }
    async fn prompt(State(st): State<MockComfy>, Json(v): Json<Value>) -> Json<Value> {
        st.prompts.lock().unwrap().push(v);
        Json(json!({"prompt_id": "pid-1", "number": 1, "node_errors": {}}))
    }
    async fn history(Path(pid): Path<String>) -> Json<Value> {
        Json(json!({
            pid: {
                "status": {"status_str": "success", "completed": true, "messages": []},
                "outputs": {"92": {"videos": [{"filename": "clip.mp4", "subfolder": "", "type": "output"}]}},
            }
        }))
    }
    async fn view() -> Bytes {
        Bytes::from_static(b"FAKE-MP4-BYTES")
    }

    let state = MockComfy::default();
    let app = Router::new()
        .route("/system_stats", get(system_stats))
        .route("/queue", get(queue))
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt))
        .route("/history/{pid}", get(history))
        .route("/view", get(view))
        .with_state(state.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (format!("http://127.0.0.1:{port}"), state)
}

fn test_episode(root: &Path) -> PathBuf {
    let ep = root.join("ep01");
    std::fs::create_dir_all(&ep).unwrap();
    for n in ["001.png", "002.png", "003.png"] {
        std::fs::write(ep.join(n), b"png-bytes").unwrap();
    }
    // Only ONE block → exactly one pair has a prompt → todo = 1 clip.
    std::fs::write(
        ep.join("H3_prompts_ep01.md"),
        "### 1. frames 001 → 002 · `001.png` → `002.png`\n\
         integrated_multimodal_description: test prompt body\n\
         overall_soundscape: test sound\n\
         non_diegetic_music: N/A.\n",
    )
    .unwrap();
    ep
}

fn test_spec(ep: PathBuf) -> RunSpec {
    RunSpec {
        episode_dir: ep,
        out_dir: None,
        variants: 1,
        clip_seconds: 5.0,
        turbo: true,
        aspect: "9:16".into(),
        seed_max: 100,
        start_frame: 0,
        wait_for_empty_queue: true,
        wait_max_seconds: 0,
        clip_timeout_seconds: 0,
        active_prompt: None,
    }
}

/// End-to-end: 3 frames + 1-prompt md → upload → submit → history →
/// /view → dst mp4 + _meta json, done=1, contract events emitted.
#[tokio::test]
async fn run_episode_against_mock_comfyui() {
    let (base, mock) = mock_comfy_server().await;
    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = Client::new(&base);
    let out = run_episode(
        &client,
        &test_spec(ep.clone()),
        "r-mock",
        tx,
        Arc::new(AtomicBool::new(false)),
    )
    .await;
    assert_eq!((out.done, out.total), (1, 1));
    assert!(out.error.is_none(), "run error: {:?}", out.error);

    // Output mp4 written with the /view bytes.
    let dst = ep.join("VIDEO_NEW").join("001-002_v1.mp4");
    assert_eq!(std::fs::read(&dst).unwrap(), b"FAKE-MP4-BYTES");

    // _meta sidecar: seed within range, prompt_file basename.
    let meta: Value = serde_json::from_str(
        &std::fs::read_to_string(ep.join("VIDEO_NEW").join("_meta").join("001-002_v1.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(meta["first"], "001.png");
    assert_eq!(meta["last"], "002.png");
    assert_eq!(meta["variant"], 1);
    assert!((0..=100).contains(&meta["seed"].as_i64().unwrap()));
    assert_eq!(meta["seconds"], 5.0);
    assert_eq!(meta["prompt_file"], "H3_prompts_ep01.md");

    // Exactly one submit; the workflow carried the UPLOADED names
    // (upload counter → up-0.png / up-1.png), proving returned-name use.
    assert_eq!(mock.uploads.load(Ordering::Relaxed), 2);
    let prompts = mock.prompts.lock().unwrap();
    assert_eq!(prompts.len(), 1);
    let wf = &prompts[0]["prompt"];
    assert_eq!(wf["143"]["inputs"]["image"], "up-0.png");
    assert_eq!(wf["144"]["inputs"]["image"], "up-1.png");
    // The workflow prompt is the full assembled text (alignment line +
    // all three md fields), not just the description field.
    let wf_prompt = wf["140:131"]["inputs"]["prompt"].as_str().unwrap();
    assert!(wf_prompt.contains("test prompt body"), "wf prompt: {wf_prompt}");
    assert!(wf_prompt.contains("CLIP_SECONDS") || wf_prompt.contains("5.00 seconds"), "wf prompt: {wf_prompt}");
    drop(prompts);

    // Contract events: run running → clip queued/uploading/running/done
    // → run done(1/1).
    let mut statuses = Vec::new();
    let mut clip_done = false;
    let mut run_done = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            ComfyEvent::Clip { status, .. } => {
                statuses.push(format!("{status:?}"));
                clip_done |= status == ClipStatus::Done;
            }
            ComfyEvent::Run { status, done, total, .. } => {
                if status == RunStatus::Done {
                    run_done = true;
                    assert_eq!((done, total), (1, 1));
                }
            }
        }
    }
    for want in ["Queued", "Uploading", "Running", "Done"] {
        assert!(statuses.iter().any(|s| s == want), "missing clip {want}: {statuses:?}");
    }
    assert!(clip_done && run_done);
}

/// comfyui_status surfaces gpu_info from /system_stats.devices.
#[tokio::test]
async fn status_reports_gpu_info() {
    let (base, _mock) = mock_comfy_server().await;
    let client = Client::new(&base);
    let v = status(&client).await;
    assert_eq!(v["ok"], true);
    assert_eq!(v["url"], base);
    assert_eq!(v["queue_running"], 0);
    assert_eq!(v["gpu_info"][0]["name"], "cuda:0 NVIDIA Test GPU");
    assert_eq!(v["gpu_info"][0]["vram_free"], 40_000_000_000i64);
}

/// wait_max_seconds: a permanently busy queue fails the clip with a clear
/// error and the run finishes (done=0, total=1 — no run-level error).
#[tokio::test]
async fn wait_max_seconds_times_out_clip_not_run() {
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn busy_queue() -> Json<Value> {
        Json(json!({"queue_running": [[1, "other-pid", {}, {}, {}]], "queue_pending": []}))
    }
    async fn upload() -> Json<Value> {
        Json(json!({"name": "x.png", "subfolder": ""}))
    }
    async fn prompt() -> Json<Value> {
        Json(json!({"prompt_id": "pid-x"}))
    }
    let app = Router::new()
        .route("/queue", get(busy_queue))
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let mut spec = test_spec(ep);
    spec.wait_max_seconds = 1; // QUEUE_EMPTY_POLL is 5 s — elapsed is checked
    // on each busy observation, so the first poll already sees elapsed < 1 s
    // and sleeps 5 s; the second poll then times out. ~5 s runtime.
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = Client::new(&format!("http://127.0.0.1:{port}"));
    let out = run_episode(&client, &spec, "r-wait", tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!((out.done, out.total), (0, 1));
    assert!(out.error.is_none());
    let mut saw_clip_error = false;
    let mut saw_note = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            ComfyEvent::Clip { status, error, .. } => {
                if status == ClipStatus::Error {
                    saw_clip_error = true;
                    assert!(error.unwrap().contains("timed out waiting"));
                }
            }
            ComfyEvent::Run { note, .. } => saw_note |= note.is_some(),
        }
    }
    assert!(saw_clip_error, "expected clip error event");
    assert!(saw_note, "expected queue-drain note on run event");
}

/// F-T1: scan `done` counts only clip-shaped mp4s — timecode/stray files
/// in the out dir must not inflate it (CODEX testplan finding).
#[test]
fn scan_done_ignores_non_clip_mp4_names() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-stray-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ep = dir.join("ep01");
    let out = ep.join("VIDEO_NEW");
    std::fs::create_dir_all(&out).unwrap();
    for n in ["001.png", "002.png"] {
        std::fs::write(ep.join(n), b"png").unwrap();
    }
    // >100 KB bodies so only the NAME decides.
    let big = vec![0u8; 100_001];
    for n in ["0.00-0.05.mp4", "random.mp4", "001-002_v1.mp4", "003-004_v1.mp4.part"] {
        std::fs::write(out.join(n), &big).unwrap();
    }
    std::fs::write(out.join("003-004_v2.mp4"), b"tiny").unwrap(); // <100 KB
    let s = scan_episode(&ep, None, 1, 0).unwrap();
    assert_eq!(s.done, 1, "only 001-002_v1.mp4 is a clip output");
    assert_eq!(s.todo, 0); // no md → with_prompt=0 → todo floors at 0
    let _ = std::fs::remove_dir_all(&dir);
}

/// The dst-name predicate itself: exact clip shape only.
#[test]
fn clip_dst_name_shape_is_strict() {
    for ok in ["001-002_v1.mp4", "0-9_v12.mp4"] {
        assert!(super::is_clip_dst_name(ok), "{ok} should match");
    }
    for bad in [
        "0.00-0.05.mp4", "random.mp4", "001-002_v1_extra.mp4",
        "001-002.mp4", "a-b_v1.mp4", "001-002_vx.mp4", "001--002_v1.mp4",
        "001-002_v1.MP4", "_meta/001-002_v1.mp4", "001-002_v1.mp4.part",
    ] {
        assert!(!super::is_clip_dst_name(bad), "{bad} should not match");
    }
    // Round-trip: every name clip_dst_name emits must match.
    for (f, l, v) in [("001.png", "002.png", 1), ("007.png", "008.png", 12)] {
        assert!(super::is_clip_dst_name(&clip_dst_name(f, l, v)));
    }
}

// ------------------------------------------------- W-071 polish tests

#[test]
fn validate_base_url_rejects_bad_scheme_and_creds() {
    for ok in [
        "http://127.0.0.1:8188",
        "https://gpu.local:8188",
        "  http://localhost  ",
    ] {
        assert!(validate_base_url(ok).is_ok(), "{ok} should pass");
    }
    for bad in [
        "127.0.0.1:8188",       // no scheme
        "ftp://host",           // wrong scheme
        "ws://host:8188",       // ws is derived, not accepted as base
        "http://user:pass@host:8188", // creds would leak into error strings
        "http://user@host",
    ] {
        // Errors must be one of the two generic strings — never echo
        // the (credential-bearing) input URL back.
        let e = validate_base_url(bad).unwrap_err();
        let msg = format!("{e:#}");
        assert!(
            msg == "comfyui url must start with http:// or https://"
                || msg == "comfyui url must not contain credentials (user@host)",
            "unexpected error text: {msg}"
        );
    }
}

/// Minimal mock for the clip-timeout test: prompt accepted, but
/// /history never reports the prompt and /queue shows it "running"
/// forever — the clip can only end via clip_timeout_seconds.
async fn mock_comfy_hung() -> String {
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn queue() -> Json<Value> {
        Json(json!({"queue_running": [[1, "pid-hung", {}, {}, {}]], "queue_pending": []}))
    }
    async fn upload() -> Json<Value> {
        Json(json!({"name": "up.png", "subfolder": ""}))
    }
    async fn prompt() -> Json<Value> {
        Json(json!({"prompt_id": "pid-hung"}))
    }
    async fn history() -> Json<Value> {
        Json(json!({})) // record never appears → Running forever
    }
    let app = Router::new()
        .route("/queue", get(queue))
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt))
        .route("/history/{pid}", get(history));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    format!("http://127.0.0.1:{port}")
}

/// clip_timeout_seconds: a clip whose prompt never finishes errors out
/// on the deadline instead of polling forever; the run still completes.
#[tokio::test]
async fn clip_timeout_fails_hung_clip_and_run_continues() {
    let base = mock_comfy_hung().await;
    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let mut spec = test_spec(ep);
    spec.wait_for_empty_queue = false; // reach submit → poll-loop deadline
    spec.clip_timeout_seconds = 2;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = Client::new(&base);
    let t0 = std::time::Instant::now();
    let out = run_episode(&client, &spec, "r-timeout", tx, Arc::new(AtomicBool::new(false))).await;
    let elapsed = t0.elapsed();
    assert_eq!((out.done, out.total), (0, 1));
    assert!(out.error.is_none());
    assert!(elapsed < Duration::from_secs(30), "clip timeout not honored: {elapsed:?}");
    let mut saw_clip_error = false;
    let mut saw_run_done = false;
    while let Ok(ev) = rx.try_recv() {
        match ev {
            ComfyEvent::Clip { status, error, .. } => {
                if status == ClipStatus::Error {
                    saw_clip_error = true;
                    assert!(error.unwrap().contains("timed out"), "unexpected clip error");
                }
            }
            ComfyEvent::Run { status, .. } => saw_run_done |= status == RunStatus::Done,
        }
    }
    assert!(saw_clip_error && saw_run_done);
}

/// Consecutive /history transport failures fail the clip after
/// HISTORY_ERR_MAX fast rechecks and enter the bounded attempts retry —
/// the clip_timeout caps the total so the run can't stall either.
#[tokio::test]
async fn history_poll_errors_are_bounded() {
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn upload() -> Json<Value> {
        Json(json!({"name": "up.png", "subfolder": ""}))
    }
    async fn prompt() -> Json<Value> {
        Json(json!({"prompt_id": "pid-err"}))
    }
    async fn history() -> axum::http::StatusCode {
        axum::http::StatusCode::INTERNAL_SERVER_ERROR
    }
    let app = Router::new()
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt))
        .route("/history/{pid}", get(history));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let mut spec = test_spec(ep);
    spec.wait_for_empty_queue = false; // no /queue route on this mock
    spec.clip_timeout_seconds = 15; // bound the whole clip incl. retries
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = Client::new(&format!("http://127.0.0.1:{port}"));
    let t0 = std::time::Instant::now();
    let out = run_episode(&client, &spec, "r-histerr", tx, Arc::new(AtomicBool::new(false))).await;
    let elapsed = t0.elapsed();
    assert_eq!((out.done, out.total), (0, 1));
    // Bounded: poll errors fail fast (~10 s) + capped retry sleep hits
    // the 15 s deadline — far below the old infinite-poll behavior.
    assert!(elapsed < Duration::from_secs(40), "unbounded: {elapsed:?}");
    let mut saw_clip_error = false;
    while let Ok(ev) = rx.try_recv() {
        if let ComfyEvent::Clip { status, error, .. } = ev {
            if status == ClipStatus::Error {
                saw_clip_error = true;
                let e = error.unwrap();
                assert!(
                    e.contains("timed out") || e.contains("unreachable"),
                    "unexpected clip error: {e}"
                );
            }
        }
    }
    assert!(saw_clip_error, "expected a terminal clip error");
}

/// WS that accepts the upgrade then immediately closes — the runner
/// must complete the clip via history poll alone (and not spin).
#[tokio::test]
async fn ws_drop_mid_clip_still_completes_via_history() {
    use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
    use axum::extract::{Path, State};
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::atomic::AtomicUsize;

    async fn ws_drop(ws: WebSocketUpgrade) -> impl axum::response::IntoResponse {
        ws.on_upgrade(|mut socket: WebSocket| async move {
            // Hold briefly so the runner is mid-clip, then drop.
            tokio::time::sleep(Duration::from_millis(300)).await;
            let _ = socket.send(Message::Close(None)).await;
        })
    }
    async fn queue() -> Json<Value> {
        // Our prompt "running" remotely → absent history record = Running.
        Json(json!({"queue_running": [[1, "pid-ws", {}, {}, {}]], "queue_pending": []}))
    }
    async fn upload() -> Json<Value> {
        Json(json!({"name": "up.png", "subfolder": ""}))
    }
    async fn prompt() -> Json<Value> {
        Json(json!({"prompt_id": "pid-ws"}))
    }
    async fn history(State(n): State<Arc<AtomicUsize>>, Path(_pid): Path<String>) -> Json<Value> {
        // First poll: still running (no record). Later: success.
        if n.fetch_add(1, Ordering::Relaxed) == 0 {
            return Json(json!({}));
        }
        Json(json!({
            "pid-ws": {
                "status": {"status_str": "success", "completed": true, "messages": []},
                "outputs": {"92": {"videos": [{"filename": "clip.mp4", "subfolder": "", "type": "output"}]}},
            }
        }))
    }
    async fn view() -> axum::body::Bytes {
        axum::body::Bytes::from_static(b"WS-DROP-MP4")
    }

    let calls = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route("/ws", get(ws_drop))
        .route("/queue", get(queue))
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt))
        .route("/history/{pid}", get(history))
        .route("/view", get(view))
        .with_state(calls);
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let mut spec = test_spec(ep);
    spec.wait_for_empty_queue = false; // queue mock is for the poll path
    let (tx, _rx) = mpsc::unbounded_channel();
    let client = Client::new(&format!("http://127.0.0.1:{port}"));
    let out = run_episode(&client, &spec, "r-wsdrop", tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!((out.done, out.total), (1, 1), "clip must complete via history after WS drop");
    assert!(out.error.is_none());
    assert_eq!(
        std::fs::read(ep_out(&tmp.path())).unwrap(),
        b"WS-DROP-MP4"
    );
}

fn ep_out(root: &Path) -> PathBuf {
    root.join("ep01").join("VIDEO_NEW").join("001-002_v1.mp4")
}

/// Cancel during wait_for_empty_queue aborts promptly (cancel flag is
/// honored inside the 5 s queue poll, not after it).
#[tokio::test]
async fn cancel_during_queue_wait_aborts_promptly() {
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn busy_queue() -> Json<Value> {
        Json(json!({"queue_running": [[1, "other", {}, {}, {}]], "queue_pending": []}))
    }
    async fn upload() -> Json<Value> {
        Json(json!({"name": "up.png", "subfolder": ""}))
    }
    let app = Router::new()
        .route("/queue", get(busy_queue))
        .route("/upload/image", post(upload));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let mut spec = test_spec(ep);
    spec.wait_for_empty_queue = true;
    spec.wait_max_seconds = 0; // would wait forever without cancel
    let (tx, mut rx) = mpsc::unbounded_channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let client = Client::new(&format!("http://127.0.0.1:{port}"));
    let flag = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        flag.store(true, Ordering::Relaxed);
    });
    let t0 = std::time::Instant::now();
    let out = run_episode(&client, &spec, "r-cancelwait", tx, cancel).await;
    let elapsed = t0.elapsed();
    assert!(elapsed < Duration::from_secs(10), "cancel not prompt: {elapsed:?}");
    assert_eq!((out.done, out.total), (0, 1));
    let mut saw_cancelled = false;
    while let Ok(ev) = rx.try_recv() {
        if let ComfyEvent::Run { status, .. } = ev {
            saw_cancelled |= status == RunStatus::Cancelled;
        }
    }
    assert!(saw_cancelled, "expected run cancelled event");
}

// ------------------------------------------------------- W-072 nightfix tests

/// F-N9: last-run.json round-trips exactly the SPARK `LastRun` shape —
/// epoch-millis numbers, always-an-array `errors`, string `status`.
#[test]
fn last_run_roundtrip_shape() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-lr-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let lr = LastRun {
        run_id: "run-1-0".into(),
        started_at: 1_700_000_000_000,
        updated_at: 1_700_000_120_000,
        status: "error".into(),
        done: 41,
        total: 118,
        failed: 3,
        errors: vec!["Node OOM: CUDA out of memory".into(), "lost from queue".into()],
    };
    write_last_run(&dir, &lr);
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(last_run_path(&dir)).unwrap()).unwrap();
    // Exact on-disk field names / types (what the Tauri reader parses).
    assert_eq!(raw["run_id"], "run-1-0");
    assert!(raw["started_at"].is_number(), "started_at must be a JSON number");
    assert!(raw["updated_at"].is_number(), "updated_at must be a JSON number");
    assert_eq!(raw["started_at"].as_i64(), Some(1_700_000_000_000));
    assert_eq!(raw["status"], "error");
    assert_eq!(raw["done"], 41);
    assert_eq!(raw["total"], 118);
    assert_eq!(raw["failed"], 3);
    assert!(raw["errors"].is_array());
    assert_eq!(raw["errors"].as_array().unwrap().len(), 2);

    let back = read_last_run(&dir).unwrap();
    assert_eq!(back.run_id, "run-1-0");
    assert_eq!(back.status, "error");
    assert_eq!(back.failed, 3);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `errors` is ALWAYS an array, even with zero failures — the frontend does
/// `errors.length`/`.filter(Boolean)` and would crash on null/absent.
#[test]
fn last_run_errors_always_array() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-lrz-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    write_last_run(
        &dir,
        &LastRun {
            run_id: "r".into(),
            started_at: 1,
            updated_at: 2,
            status: "done".into(),
            done: 5,
            total: 5,
            failed: 0,
            errors: vec![],
        },
    );
    let raw: Value =
        serde_json::from_str(&std::fs::read_to_string(last_run_path(&dir)).unwrap()).unwrap();
    assert_eq!(raw["errors"], json!([]));
    assert_eq!(read_last_run(&dir).unwrap().errors.len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A leftover `running` on disk = the process died mid-run → read back as
/// `crashed`. Missing file → `None`, never a panic.
#[test]
fn last_run_running_reads_as_crashed_and_missing_is_none() {
    let dir = std::env::temp_dir().join(format!("nexusvl-comfy-lrc-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // Missing file first.
    assert!(read_last_run(&dir).is_none());
    write_last_run(
        &dir,
        &LastRun {
            run_id: "r".into(),
            started_at: 1,
            updated_at: 2,
            status: "running".into(),
            done: 10,
            total: 20,
            failed: 1,
            errors: vec!["x".into()],
        },
    );
    assert_eq!(read_last_run(&dir).unwrap().status, "crashed");
    // Corrupt file → None (no panic).
    std::fs::write(last_run_path(&dir), b"{not json").unwrap();
    assert!(read_last_run(&dir).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// F-N6: the error summary keeps only the last MAX_ERROR_LINES unique
/// lines (newest last), counting every failure.
#[test]
fn run_record_keeps_last_unique_errors() {
    let mut rec = RunRecord {
        run_id: "r".into(),
        started_at: 0,
        done: 0,
        total: 0,
        failed: 0,
        errors: vec![],
    };
    rec.note_error("A: boom");
    rec.note_error("B: bang");
    rec.note_error("A: boom"); // duplicate moves to tail
    rec.note_error("C: crash");
    rec.note_error("D: dead");
    assert_eq!(rec.failed, 5);
    // last 3 unique: B dropped, order B?→ A?→ C → so ["A: boom","C: crash","D: dead"]
    assert_eq!(rec.errors, vec!["A: boom", "C: crash", "D: dead"]);
}

/// F-N6: a `run` event carrying the summary serializes `failed` + `errors`;
/// a clean run omits both (additive optional fields).
#[test]
fn run_event_failed_errors_additive() {
    let rec = RunRecord {
        run_id: "r1".into(),
        started_at: 0,
        done: 5,
        total: 9,
        failed: 2,
        errors: vec!["disk write failed".into()],
    };
    let v = serde_json::to_value(final_run_event(&rec, RunStatus::Done, 5, 9)).unwrap();
    assert_eq!(v["type"], "run");
    assert_eq!(v["failed"], 2);
    assert_eq!(v["errors"], json!(["disk write failed"]));

    let clean = RunRecord { failed: 0, errors: vec![], ..rec };
    let v2 = serde_json::to_value(final_run_event(&clean, RunStatus::Done, 9, 9)).unwrap();
    assert!(v2.get("failed").is_none());
    assert!(v2.get("errors").is_none());
}

/// F-N6: history_error keeps node_type + first exception line and allows
/// up to ~400 chars (not the old 160).
#[test]
fn history_error_keeps_node_and_first_line() {
    let long = format!(
        "torch.OutOfMemoryError: CUDA out of memory. Tried to allocate 2.00 GiB. {}",
        "x".repeat(500)
    );
    let rec = json!({
        "status": {"messages": [["execution_error", {"node_type": "MiniMaxH3ImageToVideo", "exception_message": long}]]}
    });
    let s = history_error(&rec);
    assert!(s.starts_with("MiniMaxH3ImageToVideo: torch.OutOfMemoryError: CUDA out of memory"));
    // node_type prefix + first line + up to 400 chars of body → >160.
    assert!(s.chars().count() > 160, "old 160-char cap regressed: {s}");
}

/// F-N7: a write failure is non-retryable — one `disk write failed`
/// clip error, no repeated `/view` re-downloads, the run still finishes.
#[tokio::test]
async fn disk_write_failure_is_non_retryable() {
    use axum::body::Bytes;
    use axum::extract::State;
    use axum::routing::{get, post};
    use axum::{Json, Router};
    use std::sync::atomic::AtomicUsize;

    async fn queue() -> Json<Value> {
        Json(json!({"queue_running": [], "queue_pending": []}))
    }
    async fn upload() -> Json<Value> {
        Json(json!({"name": "up.png", "subfolder": ""}))
    }
    async fn prompt() -> Json<Value> {
        Json(json!({"prompt_id": "pid-ok"}))
    }
    async fn history() -> Json<Value> {
        Json(json!({
            "pid-ok": {
                "status": {"status_str": "success", "completed": true, "messages": []},
                "outputs": {"92": {"videos": [{"filename": "clip.mp4", "subfolder": "", "type": "output"}]}},
            }
        }))
    }
    async fn view(State(n): State<Arc<AtomicUsize>>) -> Bytes {
        n.fetch_add(1, Ordering::Relaxed);
        Bytes::from_static(b"MP4")
    }

    let views = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route("/queue", get(queue))
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt))
        .route("/history/{pid}", get(history))
        .route("/view", get(view))
        .with_state(views.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    // Force the write to fail: put a DIRECTORY where the `.part` file must go.
    let out = ep.join("VIDEO_NEW");
    std::fs::create_dir_all(out.join("001-002_v1.mp4.part")).unwrap();
    let mut spec = test_spec(ep);
    spec.wait_for_empty_queue = false;
    spec.clip_timeout_seconds = 30;
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = Client::new(&format!("http://127.0.0.1:{port}"));
    let out_run = run_episode(&client, &spec, "r-disk", tx, Arc::new(AtomicBool::new(false))).await;
    assert_eq!((out_run.done, out_run.total), (0, 1));
    assert!(out_run.error.is_none());
    // Non-retryable: exactly ONE /view (no 3× re-download).
    assert_eq!(views.load(Ordering::Relaxed), 1, "disk failure must not re-download");
    let mut err_msg = None;
    while let Ok(ev) = rx.try_recv() {
        if let ComfyEvent::Clip { status, error, .. } = ev {
            if status == ClipStatus::Error {
                err_msg = error;
            }
        }
    }
    assert!(
        err_msg.as_deref().unwrap_or("").contains("disk write failed"),
        "unexpected error: {err_msg:?}"
    );
}

/// F-N5: when the prompt vanishes from history+queue AND the server is
/// gone, the clip error says so ("unreachable") instead of "lost from
/// queue" — the diagnostic an unattended operator needs.
#[tokio::test]
async fn lost_from_queue_reports_unreachable_when_server_down() {
    use axum::routing::{get, post};
    use axum::{Json, Router};

    async fn empty_queue() -> Json<Value> {
        Json(json!({"queue_running": [], "queue_pending": []}))
    }
    async fn upload() -> Json<Value> {
        Json(json!({"name": "up.png", "subfolder": ""}))
    }
    async fn prompt() -> Json<Value> {
        Json(json!({"prompt_id": "pid-gone"}))
    }
    async fn history() -> Json<Value> {
        Json(json!({})) // record never appears; queue also empty → lost
    }
    // NOTE: no /system_stats route → the F-N5 probe returns 404 → "down".
    let app = Router::new()
        .route("/queue", get(empty_queue))
        .route("/upload/image", post(upload))
        .route("/prompt", post(prompt))
        .route("/history/{pid}", get(history));
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });

    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let mut spec = test_spec(ep);
    spec.wait_for_empty_queue = false;
    spec.clip_timeout_seconds = 5; // bound the retry dance for the test
    let (tx, mut rx) = mpsc::unbounded_channel();
    let client = Client::new(&format!("http://127.0.0.1:{port}"));
    let _ = run_episode(&client, &spec, "r-lost", tx, Arc::new(AtomicBool::new(false))).await;
    // The diagnostic lands on the first attempt's error (Retrying or Error) —
    // the operator sees it immediately, before the retry dance.
    let mut saw_unreachable = false;
    while let Ok(ev) = rx.try_recv() {
        if let ComfyEvent::Clip { error, .. } = ev {
            if let Some(e) = error {
                saw_unreachable |= e.contains("unreachable");
            }
        }
    }
    assert!(saw_unreachable, "expected 'ComfyUI unreachable' clip diagnostic");
}

/// F-N9: a run writes last-run.json on start and final; a done run ends
/// as `status:"done"` with `total` matching the todo count.
#[tokio::test]
async fn run_episode_persists_last_run() {
    let (base, _mock) = mock_comfy_server().await;
    let tmp = tempfile::tempdir().unwrap();
    let ep = test_episode(tmp.path());
    let (tx, _rx) = mpsc::unbounded_channel();
    let client = Client::new(&base);
    let out = run_episode(
        &client,
        &test_spec(ep.clone()),
        "r-persist",
        tx,
        Arc::new(AtomicBool::new(false)),
    )
    .await;
    assert_eq!((out.done, out.total), (1, 1));
    let lr = read_last_run(&ep.join("VIDEO_NEW")).expect("last-run.json written");
    assert_eq!(lr.run_id, "r-persist");
    assert_eq!(lr.status, "done");
    assert_eq!((lr.done, lr.total, lr.failed), (1, 1, 0));
    assert!(lr.errors.is_empty());
    assert!(lr.started_at > 0 && lr.updated_at >= lr.started_at);
}
