//! "Settings > Phone": let a phone on the same Wi-Fi control this computer (crates/nexusvl-remote).
//! The service starts with the desktop app: if it was on last time it starts again (the switch is stored in `<data dir>/remote/state.json`, not in settings.json).
//! On any change (paired, revoked, phone connected / disconnected, switch toggled) it sends `nexusvl://event` `{type: "remote"}` to the page, and the page fetches the status again.

use nexusvl_core::Core;
use nexusvl_remote::server::{computer_name, Opts, PairingView, Remote, Status};
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, State};

pub struct RemoteState(pub Remote);

/// The source text of Info.plist's `NSLocalNetworkUsageDescription` (the description the system shows if macOS asks for "Local Network" permission).
/// It is here only to mark it in the dictionary (tr_key!); build.rs looks up each language's translation from this source and generates `<language>.lproj/InfoPlist.strings`.
// The program does not use it (the system reads InfoPlist.strings); it is only for the dictionary and the test
#[allow(dead_code)]
pub const LOCAL_NETWORK_USAGE: &str = nexusvl_core::tr_key!("Lets phones you paired on the same Wi-Fi find this computer");

type R<T> = Result<T, String>;

/// Build the service (not listening yet) and hand it to Tauri's state; if it was on last time, start it in the background
pub fn init(app: &AppHandle, core: &Core) {
    let h = app.clone();
    let on_change = std::sync::Arc::new(move || {
        let _ = h.emit("nexusvl://event", json!({"type": "remote"}));
    });
    let mut opts = Opts { name: computer_name(), on_change: Some(on_change), bind: None, bonjour: true };
    // Dev/debug: listen only on 127.0.0.1 and skip the Bonjour broadcast (so testing does not trigger firewall and "Local Network" prompts and the test build is invisible on the LAN; not included in release builds)
    #[cfg(debug_assertions)]
    if let Some(ip) = std::env::var("CAPTAE_TEST_REMOTE_BIND").ok().and_then(|s| s.parse().ok()) {
        tracing::info!("Test switch CAPTAE_TEST_REMOTE_BIND is on: remote control listens only on {ip} and skips the Bonjour broadcast");
        opts.bind = Some(ip);
        opts.bonjour = false;
    }
    let remote = Remote::new(core.clone(), opts);
    app.manage(RemoteState(remote.clone()));
    tauri::async_runtime::spawn(async move { remote.start_if_enabled().await });
}

/// On exit: stop listening and send a Bonjour goodbye (so the phone knows at once that the computer is gone)
pub fn shutdown(app: &AppHandle) {
    if let Some(r) = app.try_state::<RemoteState>() {
        r.0.stop();
    }
}

/// Switch, port, address, paired phones
#[tauri::command]
pub fn remote_status(st: State<RemoteState>) -> Status {
    st.0.status()
}

/// Turn "Let phones connect to this computer" on / off
#[tauri::command]
pub async fn remote_enable(st: State<'_, RemoteState>, on: bool) -> R<Status> {
    st.0.set_enabled(on).await.map_err(|e| e.to_string())
}

/// The current QR code content and 6-digit code (regenerated when expired or on `refresh`)
#[tauri::command]
pub fn remote_pairing(st: State<RemoteState>, refresh: Option<bool>) -> R<PairingView> {
    st.0.pairing(refresh.unwrap_or(false)).map_err(|e| e.to_string())
}

/// Revoke a phone
#[tauri::command]
pub fn remote_revoke(st: State<RemoteState>, id: String) -> R<Status> {
    st.0.revoke(&id).map_err(|e| e.to_string())?;
    Ok(st.0.status())
}

#[cfg(test)]
mod tests {
    use super::LOCAL_NETWORK_USAGE;

    /// The English written in Info.plist matches the dictionary, and build.rs's per-language descriptions find this same source text (change all three together when rewording)
    #[test]
    fn local_network_usage() {
        let plist = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Info.plist")).unwrap();
        let en: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../crates/nexusvl-core/locales/en/app.json")).unwrap()).unwrap();
        let text = en[LOCAL_NETWORK_USAGE].as_str().expect("the English dictionary has this entry");
        assert!(plist.contains(&format!("<string>{text}</string>")), "Info.plist's NSLocalNetworkUsageDescription does not match the English dictionary");
        assert!(plist.contains("<key>NSBonjourServices</key>") && plist.contains("<string>_nexusvl._tcp</string>"));
        assert!(include_str!("../build.rs").contains(LOCAL_NETWORK_USAGE), "the source text build.rs looks up does not match this one");
    }
}
