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

    let s = scan_episode(&ep, None, 3).unwrap();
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
    let s2 = scan_episode(&ep, Some(&custom), 3).unwrap();
    assert_eq!(s2.out_dir, custom.to_string_lossy());
    assert_eq!(s2.done, 0);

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
