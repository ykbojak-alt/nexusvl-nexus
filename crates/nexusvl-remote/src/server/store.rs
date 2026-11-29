//! `<>/remote/state.json`: , , (). 0700, 0600. 

use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Store {
    /// “Let phones connect to this computer”
    pub enabled: bool,
    /// The port listened on last time (the phone remembers it and uses it next time)
    pub port: Option<u16>,
    pub devices: Vec<Device>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    /// ios / android / other
    pub platform: String,
 /// SHA-256(). 
    pub token_hash: String,
    pub paired_at: i64,
    #[serde(default)]
    pub last_seen: Option<i64>,
}

impl Store {
    pub fn load(dir: &Path) -> Store {
        std::fs::read(dir.join("state.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    /// Write a temporary file first, then rename (quitting halfway leaves no corrupt file)
    pub fn save(&self, dir: &Path) -> Result<()> {
        private_dir(dir)?;
        let tmp = dir.join("state.json.tmp");
        write_private(&tmp, &serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, dir.join("state.json"))?;
        Ok(())
    }
}

/// Create a directory with permissions 0700
pub fn private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Write a file that's 0600 from the moment it's created (not write it then change permissions)
pub fn write_private(p: &Path, b: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    let mut f = o.open(p)?;
    f.write_all(b)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}
