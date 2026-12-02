//! `nexusvl-render` — headless editor-engine CLI (E1-T6, feature `cli`).
//!
//! ```text
//! nexusvl-render validate --project <dir>
//! nexusvl-render document --project <dir> [--out render.json]
//! nexusvl-render export  --project <dir> --out <file.mp4> [--document render.json] [--preset <id>] [--overwrite]
//! nexusvl-render presets
//! nexusvl-render thumbnail --input <file.mp4> --at <ms> --out <poster.jpg>
//! nexusvl-render captions import --in <captions.srt|.ass|.json> --out <captions.json> [--format auto|srt|ass|ssa|json] [--duration-ms <ms>]
//! ```
//! Exit codes: 0 ok, 2 validation error, 3 export error.

use nexusvl_editor_engine::contract::{build_render_document, load_project, validate_project};
use nexusvl_editor_engine::document::RenderDocument;
use nexusvl_editor_engine::export::{export_headless, presets, thumbnail, ExportRequest};
use nexusvl_editor_engine::media::Tools;
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!("  nexusvl-render validate --project <dir>");
    eprintln!("  nexusvl-render document --project <dir> [--out render.json]");
    eprintln!("  nexusvl-render export --project <dir> --out <file.mp4> [--document render.json] [--preset <id>] [--aspect <16:9|9:16|1:1|4:5|source>] [--layout <template>] [--overwrite]");
    eprintln!("  nexusvl-render presets");
    eprintln!("  nexusvl-render thumbnail --input <file.mp4> --at <ms> --out <poster.jpg>");
    eprintln!("  nexusvl-render captions import --in <file> --out <captions.json> [--format auto|srt|ass|ssa|json] [--duration-ms <ms>]");
    std::process::exit(64);
}

/// Minimal flag parser: `--key value` / `--flag` pairs after the subcommand.
fn parse_args(args: &[String]) -> (String, Vec<(String, Option<String>)>) {
    if args.is_empty() {
        usage();
    }
    let cmd = args[0].clone();
    let mut flags = Vec::new();
    let mut i = 1;
    while i < args.len() {
        let a = &args[i];
        if !a.starts_with("--") {
            usage();
        }
        let key = a[2..].to_string();
        if i + 1 < args.len() && !args[i + 1].starts_with("--") {
            flags.push((key, Some(args[i + 1].clone())));
            i += 2;
        } else {
            flags.push((key, None));
            i += 1;
        }
    }
    (cmd, flags)
}

fn get<'a>(flags: &'a [(String, Option<String>)], key: &str) -> Option<&'a str> {
    flags.iter().find(|(k, _)| k == key).and_then(|(_, v)| v.as_deref())
}

fn has(flags: &[(String, Option<String>)], key: &str) -> bool {
    flags.iter().any(|(k, v)| k == key && v.is_none())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // `captions import …` is a two-word subcommand — fold it into one cmd.
    let (cmd, flags) = if args.first().map(String::as_str) == Some("captions")
        && args.get(1).map(String::as_str) == Some("import")
    {
        let mut v = vec!["captions-import".to_string()];
        v.extend(args[2..].iter().cloned());
        parse_args(&v)
    } else {
        parse_args(&args)
    };

    match cmd.as_str() {
        "validate" => {
            let Some(dir) = get(&flags, "project") else { usage() };
            let rep = validate_project(std::path::Path::new(dir));
            println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                "ok": rep.ok,
                "errors": rep.errors,
                "warnings": rep.warnings,
            })).unwrap());
            if rep.ok { ExitCode::SUCCESS } else { ExitCode::from(2) }
        }
        "document" => {
            let Some(dir) = get(&flags, "project") else { usage() };
            match load_project(std::path::Path::new(dir)) {
                Ok(r) => {
                    let doc = build_render_document(&r);
                    let out = get(&flags, "out").map(PathBuf::from);
                    let json = serde_json::to_string_pretty(&doc).unwrap();
                    match out {
                        Some(p) => {
                            if let Err(e) = std::fs::write(&p, &json) {
                                eprintln!("write {}: {e}", p.display());
                                return ExitCode::from(3);
                            }
                            eprintln!("wrote {}", p.display());
                        }
                        None => println!("{json}"),
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(2)
                }
            }
        }
        "export" => {
            let project = get(&flags, "project").map(PathBuf::from);
            let out = get(&flags, "out").map(PathBuf::from);
            let Some(out) = out else { usage() };
            let document = match get(&flags, "document") {
                Some(p) => match std::fs::read_to_string(p)
                    .map_err(|e| e.to_string())
                    .and_then(|s| serde_json::from_str::<RenderDocument>(&s).map_err(|e| e.to_string()))
                {
                    Ok(d) => Some(d),
                    Err(e) => {
                        eprintln!("document: {e}");
                        return ExitCode::from(2);
                    }
                },
                None => None,
            };
            // --preset/--aspect/--layout apply to project exports by
            // stamping export.* on the built document (explicit
            // --document already carries them).
            let mut document = document;
            let needs_doc = get(&flags, "preset").is_some()
                || get(&flags, "aspect").is_some()
                || get(&flags, "layout").is_some();
            if needs_doc {
                if document.is_none() {
                    let Some(dir) = &project else {
                        eprintln!("--preset/--aspect/--layout require --project or --document");
                        return ExitCode::from(2);
                    };
                    match load_project(dir).map(|r| {
                        let mut d = build_render_document(&r);
                        d.source.project_dir = Some(dir.display().to_string());
                        d
                    }) {
                        Ok(d) => document = Some(d),
                        Err(e) => {
                            eprintln!("project: {e}");
                            return ExitCode::from(2);
                        }
                    }
                }
                let d = document.as_mut().unwrap();
                if let Some(v) = get(&flags, "preset") {
                    d.export.preset_id = v.to_string();
                }
                if let Some(v) = get(&flags, "aspect") {
                    d.export.aspect = Some(v.to_string());
                }
                if let Some(v) = get(&flags, "layout") {
                    d.export.layout_template = Some(v.to_string());
                }
            }
            let req = ExportRequest {
                project_dir: project,
                document,
                output_path: out,
                overwrite: has(&flags, "overwrite"),
                ffmpeg_path: None,
                ffprobe_path: None,
            };
            match export_headless(&req) {
                Ok(rep) => {
                    for w in &rep.warnings {
                        eprintln!("warning: {w}");
                    }
                    println!("{}", serde_json::to_string_pretty(&rep).unwrap());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("export failed: {e}");
                    ExitCode::from(3)
                }
            }
        }
        "captions-import" => {
            let (Some(input), Some(out)) = (get(&flags, "in"), get(&flags, "out")) else {
                usage()
            };
            let format = get(&flags, "format").unwrap_or("auto");
            let duration_ms: i64 = match get(&flags, "duration-ms") {
                Some(v) => match v.parse() {
                    Ok(n) => n,
                    Err(_) => {
                        eprintln!("--duration-ms must be milliseconds");
                        return ExitCode::from(2);
                    }
                },
                None => 0,
            };
            let text = match std::fs::read_to_string(input) {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("read {input}: {e}");
                    return ExitCode::from(2);
                }
            };
            match nexusvl_editor_engine::captions::parse(&text, format, duration_ms) {
                Ok(o) => {
                    for w in &o.warnings {
                        eprintln!("warning: {w}");
                    }
                    let json = serde_json::to_string_pretty(&o.doc).unwrap();
                    if let Err(e) = std::fs::write(out, &json) {
                        eprintln!("write {out}: {e}");
                        return ExitCode::from(3);
                    }
                    println!("{}", serde_json::to_string_pretty(&serde_json::json!({
                        "ok": true,
                        "format": o.format,
                        "items": o.doc.items.len(),
                        "out": out,
                    })).unwrap());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("captions import: {e}");
                    ExitCode::from(2)
                }
            }
        }
        "presets" => {
            println!("{}", serde_json::to_string_pretty(&presets::catalog()).unwrap());
            ExitCode::SUCCESS
        }
        "thumbnail" => {
            let (Some(input), Some(out), Some(at)) = (
                get(&flags, "input"),
                get(&flags, "out"),
                get(&flags, "at"),
            ) else {
                usage()
            };
            let at_ms: i64 = match at.parse() {
                Ok(v) => v,
                Err(_) => {
                    eprintln!("--at must be milliseconds");
                    return ExitCode::from(2);
                }
            };
            match Tools::resolve(None, None) {
                Ok(tools) => match thumbnail::extract(
                    &tools.ffmpeg,
                    std::path::Path::new(input),
                    at_ms,
                    std::path::Path::new(out),
                ) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(e) => {
                        eprintln!("thumbnail: {e}");
                        ExitCode::from(3)
                    }
                },
                Err(e) => {
                    eprintln!("{e}");
                    ExitCode::from(3)
                }
            }
        }
        _ => usage(),
    }
}
