//! W25 NexusVL assets probe (Rust).
//! Run: cargo test assets -- --nocapture  (from apps/desktop/src-tauri)

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};

    fn repo_root() -> PathBuf {
        // apps/desktop/src-tauri/src -> repo root
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
    }

    fn orig_root() -> PathBuf {
        PathBuf::from(r"D:\research\Captae")
    }

    fn sha256(p: &Path) -> String {
        let data = fs::read(p).expect("read");
        // simple sha256 via stdless impl not available; use a tiny hasher.
        // We'll use the DefaultHasher? No, not sha256. Use sha2 crate? not in deps.
        // Fallback: shell out to certutil or powershell on Windows.
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!(
                    "(Get-FileHash -Algorithm SHA256 '{}').Hash.ToLower()",
                    p.display()
                ),
            ])
            .output()
            .expect("powershell sha256");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn is_png(bytes: &[u8]) -> bool {
        bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A])
    }

    fn is_ico(bytes: &[u8]) -> bool {
        bytes.len() >= 4 && bytes[0] == 0x00 && bytes[1] == 0x00 && bytes[2] == 0x01 && bytes[3] == 0x00
    }

    fn is_icns(bytes: &[u8]) -> bool {
        bytes.starts_with(b"icns")
    }

    fn check_icon_file(p: &Path, failures: &mut Vec<String>) {
        let meta = match fs::metadata(p) {
            Ok(m) => m,
            Err(e) => {
                failures.push(format!("missing/unreadable {}: {e}", p.display()));
                return;
            }
        };
        if meta.len() == 0 {
            failures.push(format!("empty: {}", p.display()));
            return;
        }
        let bytes = match fs::read(p) {
            Ok(b) => b,
            Err(e) => {
                failures.push(format!("read fail {}: {e}", p.display()));
                return;
            }
        };
        let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        let ok = match ext.as_str() {
            "png" => is_png(&bytes),
            "ico" => is_ico(&bytes),
            "icns" => is_icns(&bytes),
            _ => true,
        };
        if !ok {
            failures.push(format!("bad format {} (ext={})", p.display(), ext));
        }
    }

    #[test]
    fn assets_icons_and_screenshots_and_no_dup() {
        let root = repo_root();
        let orig = orig_root();
        let mut failures: Vec<String> = Vec::new();
        let mut checked = 0usize;

        // 1) tauri icons
        let tauri_icons = root.join("apps/desktop/src-tauri/icons");
        for ext in ["ico", "icns", "png"] {
            let pat = tauri_icons.clone();
            if let Ok(rd) = fs::read_dir(&pat) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase() == ext {
                        check_icon_file(&p, &mut failures);
                        checked += 1;
                    }
                }
            } else {
                failures.push(format!("missing dir: {}", tauri_icons.display()));
            }
        }

        // 1b) extension icons
        let ext_icons = root.join("extension/icons");
        if let Ok(rd) = fs::read_dir(&ext_icons) {
            for e in rd.flatten() {
                let p = e.path();
                let ext = p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
                if ["png", "ico", "icns"].contains(&ext.as_str()) {
                    check_icon_file(&p, &mut failures);
                    checked += 1;
                }
            }
        } else {
            failures.push(format!("missing dir: {}", ext_icons.display()));
        }

        // 2) screenshots *.png
        let shots = root.join("screenshots");
        if let Ok(rd) = fs::read_dir(&shots) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase() == "png" {
                    let bytes = fs::read(&p).unwrap_or_default();
                    if bytes.is_empty() || !is_png(&bytes) {
                        failures.push(format!("bad screenshot: {}", p.display()));
                    }
                    checked += 1;
                }
            }
        } else {
            failures.push(format!("missing dir: {}", shots.display()));
        }

        // 3) src/site/public/img/*
        let site_img = root.join("apps/desktop/src/site/public/img");
        if let Ok(rd) = fs::read_dir(&site_img) {
            let mut any = false;
            for e in rd.flatten() {
                any = true;
                let p = e.path();
                let meta = fs::metadata(&p);
                if meta.map(|m| m.len() == 0).unwrap_or(true) {
                    failures.push(format!("empty site img: {}", p.display()));
                }
                checked += 1;
            }
            if !any {
                failures.push(format!("no files in {}", site_img.display()));
            }
        } else {
            failures.push(format!("missing dir: {}", site_img.display()));
        }

        // 4) not duplicates of original
        let comparisons = vec![
            (
                root.join("apps/desktop/src-tauri/icons"),
                orig.join("apps/desktop/src-tauri/icons"),
            ),
            (root.join("extension/icons"), orig.join("extension/icons")),
            (root.join("screenshots"), orig.join("screenshots")),
        ];
        for (new_dir, old_dir) in comparisons {
            if !new_dir.exists() || !old_dir.exists() {
                continue;
            }
            if let Ok(rd) = fs::read_dir(&new_dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if !p.is_file() { continue; }
                    let name = p.file_name().unwrap();
                    let op = old_dir.join(name);
                    if op.exists() {
                        let h1 = sha256(&p);
                        let h2 = sha256(&op);
                        if !h1.is_empty() && h1 == h2 {
                            failures.push(format!("duplicate of original: {} == {}", p.display(), op.display()));
                        }
                    }
                }
            }
        }

        eprintln!("ASSETS_PROBE checked={checked} failures={}", failures.len());
        for f in &failures {
            eprintln!("FAIL: {f}");
        }
        assert!(failures.is_empty(), "asset probe failures: {failures:?}");
    }
}
