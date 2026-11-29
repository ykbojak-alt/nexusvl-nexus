//! (`<>/remote/`): 
//! - `computers.json`: (, , , , , , ). ****: `SecureStore` / Keystore. 
//! - `pending.json`: "". 
//! - `saves.json`: ""( App ; 7 , ""). 
//! ,. 

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// ()
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Computer {
 /// : id
    pub fp: String,
 /// 
    pub name: String,
 /// 
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nickname: Option<String>,
    pub hosts: Vec<String>,
    pub port: u16,
 /// (, )
    pub device: String,
    pub paired_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_seen: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_used: Option<i64>,
 /// (), 
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub revoked: bool,
}

/// (`PendingTask` )
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pending {
    pub id: u64,
    pub device: String,
    pub url: String,
    pub title: Option<String>,
    pub quality: Option<String>,
    pub format: Option<String>,
    pub audio_only: bool,
    pub preset: Option<String>,
    pub created_at: i64,
 /// ()
    pub error_code: Option<String>,
    pub error_message: Option<String>,
}

/// ""(`SaveProgress` ). , 
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SaveRec {
    pub id: u64,
    pub device: String,
    pub asset_id: i64,
    pub path: String,
    pub got: u64,
    pub total: u64,
 /// running / paused / done / failed()
    pub state: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_at: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
 /// id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_asset_id: Option<i64>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct SavesFile {
    next_id: u64,
    saves: Vec<SaveRec>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ComputersFile {
    computers: Vec<Computer>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct PendingFile {
    next_id: u64,
    tasks: Vec<Pending>,
}

pub struct Store {
    dir: PathBuf,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

fn read_json<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    std::fs::read(path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
}

impl Store {
    pub fn open(dir: PathBuf) -> std::io::Result<Store> {
        std::fs::create_dir_all(&dir)?;
        Ok(Store { dir })
    }

    pub fn computers(&self) -> Vec<Computer> {
        read_json::<ComputersFile>(&self.dir.join("computers.json")).computers
    }

    pub fn save_computers(&self, list: &[Computer]) -> std::io::Result<()> {
        let f = ComputersFile { computers: list.to_vec() };
        write_atomic(&self.dir.join("computers.json"), &serde_json::to_vec_pretty(&f)?)
    }

 /// 
    pub fn pending(&self) -> (Vec<Pending>, u64) {
        let f = read_json::<PendingFile>(&self.dir.join("pending.json"));
        let next = f.next_id.max(f.tasks.iter().map(|t| t.id + 1).max().unwrap_or(1)).max(1);
        (f.tasks, next)
    }

    pub fn save_pending(&self, tasks: &[Pending], next_id: u64) -> std::io::Result<()> {
        let f = PendingFile { next_id, tasks: tasks.to_vec() };
        write_atomic(&self.dir.join("pending.json"), &serde_json::to_vec_pretty(&f)?)
    }
}

impl Store {
 /// 
    pub fn saves(&self) -> (Vec<SaveRec>, u64) {
        let f = read_json::<SavesFile>(&self.dir.join("saves.json"));
        let next = f.next_id.max(f.saves.iter().map(|t| t.id + 1).max().unwrap_or(1)).max(1);
        (f.saves, next)
    }

    pub fn save_saves(&self, saves: &[SaveRec], next_id: u64) -> std::io::Result<()> {
        let f = SavesFile { next_id, saves: saves.to_vec() };
        write_atomic(&self.dir.join("saves.json"), &serde_json::to_vec_pretty(&f)?)
    }
}

/// 
pub fn token_key(fp: &str) -> String {
    format!("nexusvl.remote.token.{fp}")
}
