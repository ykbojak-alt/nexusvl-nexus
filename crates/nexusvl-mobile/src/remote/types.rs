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

/// A device's current state
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum DeviceStatus {
    /// This phone itself
    Local,
 /// App (`set_active(false)`), 
    Idle,
    /// Connecting (just opened, just paired, just changed address)
    Connecting,
    Online,
 /// ( Wi-Fi, NexusVL, ""), 
    Offline,
    /// Revoked on the computer: the token is already deleted, pair again
    Revoked,
    /// Secure storage doesn't have this computer's token (the keychain was cleared, or the phone was switched and a backup restored), pair again
    NeedsPairing,
}

/// A device in the device menu: this phone, or a paired computer
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MobileDevice {
 /// `"phone"`; (, , )
    pub id: String,
 /// : , ( App )
    pub name: String,
    /// The name the computer reported itself (kept even after renaming)
    pub computer_name: String,
    pub local: bool,
    pub status: DeviceStatus,
    /// Last time connected (millisecond timestamp); absent when never connected
    pub last_seen: Option<i64>,
    /// Last time a job was sent to this computer: “Send to…” defaults to the most recently used one
    pub last_used: Option<i64>,
    pub paired_at: Option<i64>,
    /// The number of downloading jobs (0 when the computer is offline)
    pub running: u32,
    /// The number of jobs waiting for the computer to come online
    pub waiting: u32,
    /// The computer's address (ordered by most recently connected) and port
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
    /// This computer is already paired (scanning again gets a new token)
    pub known: bool,
}

/// App NWBrowser / NSD `_nexusvl._tcp` 
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct DiscoveredService {
    /// Instance name (computer name)
    pub name: String,
 /// (IPv4 IPv6)
    pub hosts: Vec<String>,
    pub port: u16,
 /// TXT : `v`, `fp`, `name`
    pub txt: HashMap<String, String>,
}

/// A computer found nearby and not yet paired (listed under “Add computer”; tapping asks for 6 digits)
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct NearbyComputer {
    pub name: String,
    pub hosts: Vec<String>,
    pub port: u16,
 /// TXT (, )
    pub fingerprint: Option<String>,
    /// The last time it was discovered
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
    /// The preset name on the computer
    pub preset: Option<String>,
    /// The title the phone already knows (from reading info), shown only in “waiting for the computer”, not sent to the computer
    pub title: Option<String>,
}

/// One entry in the “waiting for the computer to come online” queue: a job added while the computer is offline, stored in the phone's data directory and sent automatically once connected
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PendingTask {
    pub id: u64,
    /// The computer to send to (certificate fingerprint)
    pub device: String,
    pub url: String,
    pub title: Option<String>,
    pub quality: Option<String>,
    pub format: Option<String>,
    pub audio_only: bool,
    pub preset: Option<String>,
    pub created_at: i64,
    /// The computer received but rejected it (bad link etc.): no longer auto-sent, waiting for the user to retry, move it to the phone, or delete it
    pub error: Option<MobileFailure>,
 /// (iOS M3U8 )
    pub can_run_here: bool,
}

/// The result of sending a job to the computer
#[derive(Debug, Clone, uniffi::Enum)]
pub enum SendResult {
    /// The computer accepted it
    Sent { job: MobileJob },
    /// The computer is offline: put in “waiting for the computer”, sent automatically once connected
    Queued { task: PendingTask },
}

/// The result of “move them all to this phone”
#[derive(Debug, Clone, uniffi::Record)]
pub struct MoveResult {
    /// Jobs already started on the phone (removed from the queue)
    pub moved: Vec<MobileJob>,
 /// (iOS , )
    pub kept: Vec<PendingTask>,
}

/// Save-to-phone state
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SaveState {
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

/// Save-to-phone (downloading a file from the computer's library to the phone) progress
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct SaveProgress {
    pub id: u64,
    /// Which computer
    pub device: String,
    pub asset_id: i64,
 /// (App )
    pub path: String,
    pub got_bytes: u64,
    /// 0 while unknown
    pub total_bytes: u64,
    /// Bytes / second
    pub speed: u64,
    pub state: SaveState,
    pub error: Option<MobileFailure>,
    /// The finish time (millisecond timestamp): the interface shows “saved to phone”. Finished records are kept 7 days
    pub done_at: Option<i64>,
 /// (`MobileCore::import_file`, , , , ): id. 
    pub local_asset_id: Option<i64>,
}

/// A job with its device (for the merged view and real-time events)
#[derive(Debug, Clone, uniffi::Record)]
pub struct DeviceJob {
 /// `"phone"` 
    pub device: String,
    pub job: MobileJob,
    /// Which phone added the job on the computer (the phone's name); absent for jobs added on the computer itself and for this phone's local ones
    pub from: Option<String>,
}

/// One group in the merged job list (one device)
#[derive(Debug, Clone, uniffi::Record)]
pub struct JobGroup {
    pub device: MobileDevice,
 /// id 
    pub jobs: Vec<DeviceJob>,
    /// Jobs waiting for this computer to come online (empty in this phone's group)
    pub pending: Vec<PendingTask>,
}

/// An item with its device
#[derive(Debug, Clone, uniffi::Record)]
pub struct DeviceAsset {
    pub device: String,
 /// : `path` (), `thumb` (, `remote_thumbnail` )
    pub asset: MobileAsset,
}

/// One segment in the merged library (one device)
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
    /// A job on the computer changed (progress at most every 250 milliseconds)
    fn on_job(&self, job: DeviceJob);
    fn on_removed(&self, device: String, id: u64);
    /// Finished on the computer and added to its library
    fn on_finished(&self, device: String, id: u64, title: String, asset_id: Option<i64>);
    /// The computer's library changed
    fn on_library(&self, device: String);
 /// (, ): `remote_jobs` / `merged_jobs`
    fn on_resync(&self, device: String);
    /// A device's state or name changed (online / offline / revoked…)
    fn on_device(&self, device: MobileDevice);
 /// (, ): `devices()`
    fn on_devices(&self);
 /// "": `pending()`
    fn on_pending(&self);
    /// One queued item was sent automatically (the computer came online)
    fn on_pending_sent(&self, task: PendingTask, job: DeviceJob);
    /// Save-to-phone progress, pause, done, failed (progress at most every 250 milliseconds)
    fn on_save(&self, save: SaveProgress);
 /// App ( `set_active(true)` ):. 
 /// `Running`, , `on_save`
    fn on_saves_restored(&self, saves: Vec<SaveProgress>);
}
