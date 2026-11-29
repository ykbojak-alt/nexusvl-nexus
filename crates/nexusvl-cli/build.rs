// Windows: write the version resource for nexusvl.exe (File version and Product version in the file properties, product name, description, copyright), same as the desktop app (written by tauri-build).
// Without it, the version in the file properties is empty (0.0.0.0) and only that one doesn't match in the installer (Devin's Windows U2).
// Uses tauri-winres, already in the dependency tree (tauri-build uses it too): MSVC uses the Windows SDK's rc.exe, the cross check (x86_64-pc-windows-gnu) uses mingw's windres.
// Only checks whether the program being built is for Windows (build.rs runs on the packaging machine; cfg!(windows) refers to that machine)
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut r = tauri_winres::WindowsResource::new();
    r.set("ProductName", "NexusVL")
        .set("FileDescription", "NexusVL command line, browser extension host and MCP server")
        .set("InternalName", "nexusvl")
        .set("OriginalFilename", "nexusvl.exe")
        .set("CompanyName", "NexusVL contributors")
        .set("LegalCopyright", "NexusVL contributors · AGPL-3.0-or-later");
    if let Err(e) = r.compile() {
        panic!("nexusvl.exe's version resource wasn't compiled in: {e}");
    }
}
