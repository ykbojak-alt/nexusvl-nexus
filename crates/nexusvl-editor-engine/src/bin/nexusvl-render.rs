//! `nexusvl-render` — headless editor-engine CLI (E1-T6, feature `cli`).
//!
//! ```text
//! nexusvl-render validate --project <dir>
//! nexusvl-render document --project <dir> [--out render.json]
//! nexusvl-render export  --project <dir> --out <file.mp4> [--document render.json] [--overwrite]
//! ```
//! Exit codes: 0 ok, 2 validation error, 3 export error.

use nexusvl_editor_engine::contract::{build_render_document, load_project, validate_project};
use nexusvl_editor_engine::document::RenderDocument;
use nexusvl_editor_engine::export::{export_headless, ExportRequest};
use std::path::PathBuf;
use std::process::ExitCode;

fn usage() -> ! {
    eprintln!("usage:");
    eprintln!("  nexusvl-render validate --project <dir>");
    eprintln!("  nexusvl-render document --project <dir> [--out render.json]");
    eprintln!("  nexusvl-render export --project <dir> --out <file.mp4> [--document render.json] [--overwrite]");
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
    let (cmd, flags) = parse_args(&args);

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
        _ => usage(),
    }
}
