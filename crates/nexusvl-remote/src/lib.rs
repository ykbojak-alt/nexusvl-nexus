//! NexusVL : Wi-Fi NexusVL. 
//!
//! - `server`(): HTTPS , , , , Bonjour. [`server`]. 
//! - `client`(): ,. [`client`] CLIENT.md. 
//! - `discover`: Rust Bonjour (iOS , NWBrowser). 
//!
//! work/mobile/PLAN.md 5.3, work/mobile/M2.md. 

pub mod proto;

#[cfg(feature = "server")]
pub mod server;

#[cfg(feature = "client")]
pub mod client;

#[cfg(feature = "discover")]
pub mod discover;
