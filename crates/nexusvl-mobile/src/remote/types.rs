//! UniFFI : , , , ,. 
//! , , (`MobileJob`, `MobileAsset`, `MobileProbe`),. 

use crate::{LibraryPage, MobileAsset, MobileFailure, MobileJob};
use std::collections::HashMap;

/// id( id )
pub const LOCAL_DEVICE: &str = "phone";

/// : App , iOS (`kSecClassGenericPassword`, `kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly`), 
/// Android Keystore (EncryptedSharedPreferences Keystore AES ). 
/// Rust ,. `nexusvl.remote.token.<>`
#[uniffi::export(with_foreign)]
pub trait SecureStore: Send + Sync {
 /// nil
    fn read(&self, key: String) -> Option<String>;
 /// true(, )
    fn write(&self, key: String, value: String) -> bool;
    fn delete(&self, key: String);
}

/// 
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeviceStatus {
 /// 
    Local,
 /// App (`set_active(false)`), 
    Idle,
 /// (, , )
    Connecting,
    Online,
 /// ( Wi-Fi, NexusVL, ""), 
    Offline,
 /// : , 
    Revoked,
 /// (, ), 
    NeedsPairing,
}

/// : , 
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MobileDevice {
 /// `"phone"`; (, , )
    pub id: String,
 /// : , ( App )
    pub name: String,
 /// ()
    pub computer_name: String,
    pub local: bool,
    pub status: DeviceStatus,
 /// (), 
    pub last_seen: Option<i64>,
 /// : "..."
    pub last_used: Option<i64>,
    pub paired_at: Option<i64>,
 /// ( 0)
    pub running: u32,
 /// 
    pub waiting: u32,
 /// ()
    pub hosts: Vec<String>,
    pub port: u16,
}

/// (" Sol MacBook Pro ")
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PairLinkInfo {
    pub name: String,
    pub hosts: Vec<String>,
    pub port: u16,
 /// , id
    pub fingerprint: String,
 /// ()
    pub known: bool,
}

/// App NWBrowser / NSD `_nexusvl._tcp` 
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DiscoveredService {
 /// ()
    pub name: String,
 /// (IPv4 IPv6)
    pub hosts: Vec<String>,
    pub port: u16,
 /// TXT : `v`, `fp`, `name`
    pub txt: HashMap<String, String>,
}

/// , ("", 6 )
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NearbyComputer {
    pub name: String,
    pub hosts: Vec<String>,
    pub port: u16,
 /// TXT (, )
    pub fingerprint: Option<String>,
 /// 
    pub seen_at: i64,
}

///. (, yt-dlp )
#[derive(Debug, Clone, Default, PartialEq, uniffi::Record)]
pub struct SendOptions {
    pub url: String,
 /// ""/ 2160p / 1080p......(, )
    pub quality: Option<String>,
 /// MP4 / WebM / MKV / MP3 / AAC / FLAC /""
    pub format: Option<String>,
    pub audio_only: bool,
 /// 
    pub preset: Option<String>,
 /// (), "", 
    pub title: Option<String>,
}

/// "": , , 
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PendingTask {
    pub id: u64,
 /// ()
    pub device: String,
    pub url: String,
    pub title: Option<String>,
    pub quality: Option<String>,
    pub format: Option<String>,
    pub audio_only: bool,
    pub preset: Option<String>,
    pub created_at: i64,
 /// (): , , 
    pub error: Option<MobileFailure>,
 /// (iOS M3U8 )
    pub can_run_here: bool,
}

/// 
#[derive(Debug, Clone, uniffi::Enum)]
pub enum SendResult {
 /// 
    Sent { job: MobileJob },
 /// : "", 
    Queued { task: PendingTask },
}

/// ""
#[derive(Debug, Clone, uniffi::Record)]
pub struct MoveResult {
 /// ()
    pub moved: Vec<MobileJob>,
 /// (iOS , )
    pub kept: Vec<PendingTask>,
}

/// 
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SaveState {
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

/// ()
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SaveProgress {
    pub id: u64,
 /// 
    pub device: String,
    pub asset_id: i64,
 /// (App )
    pub path: String,
    pub got_bytes: u64,
 /// 0
    pub total_bytes: u64,
 /// / 
    pub speed: u64,
    pub state: SaveState,
    pub error: Option<MobileFailure>,
 /// (): "". 7 
    pub done_at: Option<i64>,
 /// (`MobileCore::import_file`, , , , ): id. 
    pub local_asset_id: Option<i64>,
}

/// (, )
#[derive(Debug, Clone, uniffi::Record)]
pub struct DeviceJob {
 /// `"phone"` 
    pub device: String,
    pub job: MobileJob,
 /// (); , 
    pub from: Option<String>,
}

/// ()
#[derive(Debug, Clone, uniffi::Record)]
pub struct JobGroup {
    pub device: MobileDevice,
 /// id 
    pub jobs: Vec<DeviceJob>,
 /// ()
    pub pending: Vec<PendingTask>,
}

/// 
#[derive(Debug, Clone, uniffi::Record)]
pub struct DeviceAsset {
    pub device: String,
 /// : `path` (), `thumb` (, `remote_thumbnail` )
    pub asset: MobileAsset,
}

/// ()
#[derive(Debug, Clone, uniffi::Record)]
pub struct LibrarySection {
    pub device: MobileDevice,
    pub items: Vec<DeviceAsset>,
    pub total: u64,
 /// (, ): `items` 
    pub error: Option<MobileFailure>,
}

impl LibrarySection {
    pub fn from_page(device: MobileDevice, page: LibraryPage) -> LibrarySection {
        let id = device.id.clone();
        LibrarySection { device, total: page.total, items: page.items.into_iter().map(|asset| DeviceAsset { device: id.clone(), asset }).collect(), error: None }
    }
}

///. `CoreListener` , id; Rust , 
#[uniffi::export(with_foreign)]
pub trait RemoteListener: Send + Sync {
 /// ( 250 )
    fn on_job(&self, job: DeviceJob);
    fn on_removed(&self, device: String, id: u64);
 /// , 
    fn on_finished(&self, device: String, id: u64, title: String, asset_id: Option<i64>);
 /// 
    fn on_library(&self, device: String);
 /// (, ): `remote_jobs` / `merged_jobs`
    fn on_resync(&self, device: String);
 /// , ( / /......)
    fn on_device(&self, device: MobileDevice);
 /// (, ): `devices()`
    fn on_devices(&self);
 /// "": `pending()`
    fn on_pending(&self);
 /// ()
    fn on_pending_sent(&self, task: PendingTask, job: DeviceJob);
 /// , , , ( 250 )
    fn on_save(&self, save: SaveProgress);
 /// App ( `set_active(true)` ):. 
 /// `Running`, , `on_save`
    fn on_saves_restored(&self, saves: Vec<SaveProgress>);
}
