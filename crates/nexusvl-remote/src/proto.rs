//! : (), , 6 (SPAKE2), ,. 
//! crates/nexusvl-remote/CLIENT.md. 

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64;
use base64::Engine;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// : `/v1`, Bonjour TXT `v=1`
pub const VERSION: u32 = 1;
/// Bonjour 
pub const SERVICE_TYPE: &str = "_nexusvl._tcp.local.";
/// The default port: fixed, so the phone can find it at the same address next time; only switch to a random port when it's taken (the switch is recorded)
pub const DEFAULT_PORT: u16 = 47863;
/// How long a pairing code (the QR one-time code, the 6 digits) stays valid
pub const PAIR_TTL_MS: i64 = 5 * 60 * 1000;
/// How many times the 6 digits may be tried at most
pub const PAIR_MAX_TRIES: u32 = 5;
/// WebSocket : ()
pub const CLOSE_REVOKED: u16 = 4001;
/// WebSocket : ""
pub const CLOSE_STOPPED: u16 = 4002;

/// ( `code`). , 
pub mod code {
 /// , , (HTTP 401)
    pub const UNAUTHORIZED: &str = "UNAUTHORIZED";
 /// (HTTP 403)
    pub const NOT_ALLOWED: &str = "NOT_ALLOWED";
 /// , (HTTP 400)
    pub const BAD_REQUEST: &str = "BAD_REQUEST";
 /// / / (HTTP 404)
    pub const NOT_FOUND: &str = "NOT_FOUND";
 /// (HTTP 410)
    pub const PAIR_EXPIRED: &str = "PAIR_EXPIRED";
 /// (HTTP 403), `left`: 
    pub const PAIR_WRONG: &str = "PAIR_WRONG";
 /// 6 5 , (HTTP 410)
    pub const PAIR_VOID: &str = "PAIR_VOID";
 /// (HTTP 409)
    pub const PAIR_CLOSED: &str = "PAIR_CLOSED";
 /// Range (HTTP 416)
    pub const RANGE: &str = "RANGE";
 /// , (HTTP 400), `fail`(, docs/DESIGN.md 4.2)
    pub const FAILED: &str = "FAILED";
}

/// : (DER) SHA-256, base64url `=`(43 , )
pub fn fingerprint(cert_der: &[u8]) -> String {
    B64.encode(Sha256::digest(cert_der))
}

/// (): SHA-256 
pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

/// `n` , base64url
pub fn random_b64(n: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; n];
    rand::rng().fill_bytes(&mut b);
    B64.encode(b)
}

/// Whether two strings are equal, in time independent of content (for comparing pairing codes)
pub fn same(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

pub fn b64(b: &[u8]) -> String {
    B64.encode(b)
}

pub fn unb64(s: &str) -> Option<Vec<u8>> {
    B64.decode(s.trim()).ok()
}

// ------------------------------------------------------------------ QR code

/// : `nexusvl://pair?h=<,>&p=<>&fp=<>&c=<>&n=<>`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PairLink {
 /// (IPv4, IPv6), 
    pub hosts: Vec<String>,
    pub port: u16,
 /// ([`fingerprint`])
    pub fp: String,
    /// One-time pairing code
    pub code: String,
    /// Computer name (for display only, so the user knows which computer they're connecting to before pairing)
    pub name: String,
}

impl PairLink {
    pub fn to_uri(&self) -> String {
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        q.append_pair("h", &self.hosts.join(","));
        q.append_pair("p", &self.port.to_string());
        q.append_pair("fp", &self.fp);
        q.append_pair("c", &self.code);
        if !self.name.is_empty() {
            q.append_pair("n", &self.name);
        }
        format!("nexusvl://pair?{}", q.finish())
    }

 /// →. NexusVL , None
    pub fn parse(s: &str) -> Option<PairLink> {
        let u = url::Url::parse(s.trim()).ok()?;
        if u.scheme() != "nexusvl" || u.host_str() != Some("pair") {
            return None;
        }
        let (mut hosts, mut port, mut fp, mut code, mut name) = (vec![], None, None, None, String::new());
        for (k, v) in u.query_pairs() {
            match &*k {
                "h" => hosts = v.split(',').map(str::trim).filter(|h| !h.is_empty()).map(str::to_string).collect(),
                "p" => port = v.parse::<u16>().ok(),
                "fp" => fp = Some(v.to_string()),
                "c" => code = Some(v.to_string()),
                "n" => name = v.to_string(),
                _ => {}
            }
        }
        let fp = fp.filter(|f| unb64(f).is_some_and(|b| b.len() == 32))?;
        let code = code.filter(|c| !c.is_empty())?;
        if hosts.is_empty() {
            return None;
        }
        Some(PairLink { hosts, port: port.filter(|p| *p != 0)?, fp, code, name })
    }
}

/// + → `https://...`(IPv6 )
pub fn base_url(host: &str, port: u16) -> String {
    if host.contains(':') && !host.starts_with('[') {
        format!("https://[{host}]:{port}")
    } else {
        format!("https://{host}:{port}")
    }
}

// ------------------------------------------------------------------ 6 (SPAKE2)

/// SPAKE2 : A , B 
pub const SPAKE_ID_PHONE: &[u8] = b"nexusvl phone";
pub const SPAKE_ID_DESKTOP: &[u8] = b"nexusvl desktop";

/// : HMAC-SHA256(, ‖ ‖ ‖ ). 
/// The certificate fingerprint is bound in: when someone impersonating the computer is in between (certificate swapped), the phone sees a different fingerprint than the computer computes, so the confirmation code doesn't match;
/// 6 ,. `role` `b"desktop"` `b"phone"`
pub fn spake_confirm(key: &[u8], role: &[u8], fp: &str, msg_phone: &[u8], msg_desktop: &[u8]) -> Vec<u8> {
 let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC ");
    for part in [b"nexusvl-pair-v1" as &[u8], role, fp.as_bytes(), msg_phone, msg_desktop] {
        m.update(&(part.len() as u32).to_be_bytes());
        m.update(part);
    }
    m.finalize().into_bytes().to_vec()
}

/// Verify the confirmation code (in time independent of content)
pub fn spake_check(key: &[u8], role: &[u8], fp: &str, msg_phone: &[u8], msg_desktop: &[u8], got: &[u8]) -> bool {
 let mut m = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC ");
    for part in [b"nexusvl-pair-v1" as &[u8], role, fp.as_bytes(), msg_phone, msg_desktop] {
        m.update(&(part.len() as u32).to_be_bytes());
        m.update(part);
    }
    m.verify_slice(got).is_ok()
}

// ------------------------------------------------------------------ Requests

/// What the phone reports about itself in a pairing request
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PhoneHello {
 /// (iOS `UIDevice.name` iOS 16 "iPhone", Android ), " iPhone"
    pub name: String,
    /// ios / android
    pub platform: String,
}

/// `POST /v1/pair`: 
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairReq {
    pub code: String,
    #[serde(flatten)]
    pub phone: PhoneHello,
}

/// `POST /v1/pair/start`: 6 , `msg` SPAKE2 (base64url)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpakeStart {
    pub msg: String,
}

/// `POST /v1/pair/start` : `msg` SPAKE2 , `confirm` ( base64url)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpakeStarted {
    pub session: String,
    pub msg: String,
    pub confirm: String,
    pub name: String,
}

/// `POST /v1/pair/finish`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpakeFinish {
    pub session: String,
    pub confirm: String,
    #[serde(flatten)]
    pub phone: PhoneHello,
}

/// Pairing succeeded: the device token (given only this once; the computer stores only a hash)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Paired {
    pub token: String,
    /// The id the computer assigned to this phone, for revoking
    pub device: String,
    /// The computer name
    pub name: String,
}

/// `POST /v1/jobs`:. , yt-dlp / ffmpeg (deny_unknown_fields)
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddJob {
    pub url: String,
 /// ""/ 2160p / 1080p / 720p...()
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<String>,
 /// MP4 / WebM / MKV / MP3 / AAC / FLAC / 
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(default)]
    pub audio_only: bool,
    /// The preset name on the computer
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
}

/// `GET /v1/library` 
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LibQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub q: Option<String>,
    /// video / audio / image
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days: Option<i64>,
    /// A tag
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pair_link_roundtrip() {
 let l = PairLink { hosts: vec!["192.168.1.5".into(), "fe80::1".into()], port: 47863, fp: fingerprint(b"cert"), code: random_b64(16), name: "Sol MacBook Pro".into() };
        let u = l.to_uri();
        assert!(u.starts_with("nexusvl://pair?h="));
        assert_eq!(PairLink::parse(&u), Some(l));
        assert_eq!(PairLink::parse("https://pair?h=1&p=2"), None);
        // A fingerprint that isn't 32 bytes isn't accepted
        assert_eq!(PairLink::parse("nexusvl://pair?h=1.2.3.4&p=1&fp=abc&c=x"), None);
        assert_eq!(base_url("fe80::1", 5), "https://[fe80::1]:5");
        assert_eq!(base_url("10.0.0.2", 5), "https://10.0.0.2:5");
    }

    #[test]
    fn spake_roundtrip() {
        use spake2::{Ed25519Group, Identity, Password, Spake2};
        let id = (Identity::new(SPAKE_ID_PHONE), Identity::new(SPAKE_ID_DESKTOP));
        let (a, ma) = Spake2::<Ed25519Group>::start_a(&Password::new(b"123456"), &id.0, &id.1);
        let (b, mb) = Spake2::<Ed25519Group>::start_b(&Password::new(b"123456"), &id.0, &id.1);
        let (ka, kb) = (a.finish(&mb).unwrap(), b.finish(&ma).unwrap());
        assert_eq!(ka, kb);
        let c = spake_confirm(&kb, b"desktop", "fp", &ma, &mb);
        assert!(spake_check(&ka, b"desktop", "fp", &ma, &mb, &c));
        // Different fingerprint (a man-in-the-middle swapped the certificate) doesn't match
        assert!(!spake_check(&ka, b"desktop", "other", &ma, &mb, &c));
        // Wrong 6 digits: different key, doesn't match
        let (a2, ma2) = Spake2::<Ed25519Group>::start_a(&Password::new(b"000000"), &id.0, &id.1);
        let (b2, mb2) = Spake2::<Ed25519Group>::start_b(&Password::new(b"123456"), &id.0, &id.1);
        let (ka2, kb2) = (a2.finish(&mb2).unwrap(), b2.finish(&ma2).unwrap());
        let c2 = spake_confirm(&kb2, b"desktop", "fp", &ma2, &mb2);
        assert!(!spake_check(&ka2, b"desktop", "fp", &ma2, &mb2, &c2));
    }
}
