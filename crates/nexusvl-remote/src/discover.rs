//! Rust Bonjour (feature `discover`, mdns-sd ). 
//! iOS Apple (com.apple.developer.networking.multicast), iOS , `NWBrowser`
//! `_nexusvl._tcp`(Info.plist `NSBonjourServices`), , TXT fp [`crate::client`]. 
//! Android , NSD. 

use crate::proto;
use anyhow::Result;
use std::time::{Duration, Instant};

///. TXT fp , ""; 
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
 /// (TXT name, )
    pub name: String,
    pub fp: Option<String>,
    pub hosts: Vec<String>,
    pub port: u16,
}

/// `wait` , ()
pub async fn discover(wait: Duration) -> Result<Vec<Found>> {
    tokio::task::spawn_blocking(move || {
        let mdns = mdns_sd::ServiceDaemon::new()?;
        let rx = mdns.browse(proto::SERVICE_TYPE)?;
        let until = Instant::now() + wait;
        let mut out: Vec<Found> = vec![];
        while let Some(left) = until.checked_duration_since(Instant::now()) {
            let Ok(ev) = rx.recv_timeout(left) else { break };
            if let mdns_sd::ServiceEvent::ServiceResolved(info) = ev {
                let mut hosts: Vec<String> = info.get_addresses().iter().map(|a| a.to_string()).collect();
                hosts.sort_by_key(|h| h.contains(':'));
                let inst = info.get_fullname().trim_end_matches(proto::SERVICE_TYPE).trim_end_matches('.').to_string();
                let f = Found {
                    name: info.get_property_val_str("name").map(str::to_string).unwrap_or(inst),
                    fp: info.get_property_val_str("fp").map(str::to_string),
                    hosts,
                    port: info.get_port(),
                };
                match out.iter_mut().find(|x| x.fp.is_some() && x.fp == f.fp) {
                    Some(x) => *x = f,
                    None => out.push(f),
                }
            }
        }
        let _ = mdns.shutdown();
        Ok(out)
    })
    .await?
}
