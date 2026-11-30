//! Bonjour `_nexusvl._tcp`: mDNSResponder(`DNSServiceRegister`, macOS libSystem , ). 
//!
//! ( mdns-sd): macOS 15 , ""; 
//! mDNSResponder , NexusVL. Info.plist `NSLocalNetworkUsageDescription` `NSBonjourServices`, 
//! , (apps/desktop/src-tauri/Info.plist). 
//!
//! TXT : `v=<>`, `fp=<>`, `name=<>`. fp. 
//! (NexusVL macOS ),. 

use anyhow::Result;

///. (mDNSResponder , )
pub struct Advert {
 /// , (Drop)
    #[cfg(target_os = "macos")]
    _sd: mac::Ref,
}

/// TXT : `=`, 255 (, )
pub(crate) fn txt_record(items: &[(&str, &str)]) -> Vec<u8> {
    let mut out = vec![];
    for (k, v) in items {
        let mut s = format!("{k}={v}");
        while s.len() > 255 {
            s.pop();
        }
        out.push(s.len() as u8);
        out.extend_from_slice(s.as_bytes());
    }
    out
}

/// : , 63 (); "NexusVL"
pub(crate) fn instance_name(name: &str) -> String {
    let mut s: String = name.chars().filter(|c| !c.is_control()).collect();
    while s.len() > 63 {
        s.pop();
    }
    if s.trim().is_empty() {
        "NexusVL".into()
    } else {
        s
    }
}

impl Advert {
    pub fn register(name: &str, port: u16, fp: &str) -> Result<Advert> {
        let v = crate::proto::VERSION.to_string();
        let txt = txt_record(&[("v", &v), ("fp", fp), ("name", name)]);
        let inst = instance_name(name);
        #[cfg(target_os = "macos")]
        {
            Ok(Advert { _sd: mac::register(&inst, port, &txt)? })
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (inst, port, txt);
 tracing::info!(" Bonjour( macOS ), ");
            Ok(Advert {})
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use anyhow::{anyhow, Result};
    use std::ffi::{c_char, c_void, CString};
    use std::ptr;

    #[repr(C)]
    struct Opaque {
        _p: [u8; 0],
    }
    type DNSServiceRef = *mut Opaque;
    type Callback = Option<unsafe extern "C" fn(DNSServiceRef, u32, i32, *const c_char, *const c_char, *const c_char, *mut c_void)>;

 // dns_sd.h(libSystem )
    unsafe extern "C" {
        fn DNSServiceRegister(
            sd_ref: *mut DNSServiceRef,
            flags: u32,
            interface_index: u32,
            name: *const c_char,
            regtype: *const c_char,
            domain: *const c_char,
            host: *const c_char,
            port: u16,
            txt_len: u16,
            txt_record: *const c_void,
            callback: Callback,
            context: *mut c_void,
        ) -> i32;
        fn DNSServiceRefDeallocate(sd_ref: DNSServiceRef);
    }

    /// The handle from registering. Used only when registering and withdrawing, not read/written in between, so it can be handed across threads
    pub struct Ref(DNSServiceRef);
    unsafe impl Send for Ref {}
    unsafe impl Sync for Ref {}

    impl Drop for Ref {
        fn drop(&mut self) {
            if !self.0.is_null() {
 // , mDNSResponder 
                unsafe { DNSServiceRefDeallocate(self.0) };
            }
        }
    }

    pub fn register(name: &str, port: u16, txt: &[u8]) -> Result<Ref> {
 let name = CString::new(name).map_err(|_| anyhow!(""))?;
        let regtype = CString::new("_nexusvl._tcp").unwrap();
        let mut sd: DNSServiceRef = ptr::null_mut();
 // : (, ), DNSServiceProcessResult. 
        // The port must be in network byte order
        let err = unsafe { DNSServiceRegister(&mut sd, 0, 0, name.as_ptr(), regtype.as_ptr(), ptr::null(), ptr::null(), port.to_be(), txt.len() as u16, txt.as_ptr() as *const c_void, None, ptr::null_mut()) };
        if err != 0 || sd.is_null() {
 return Err(anyhow!("DNSServiceRegister : {err}"));
        }
        Ok(Ref(sd))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn txt_and_name() {
        assert_eq!(txt_record(&[("v", "1"), ("fp", "ab")]), b"\x03v=1\x05fp=ab".to_vec());
 let long = "".repeat(100);
        let t = txt_record(&[("name", &long)]);
        assert!(t[0] as usize == t.len() - 1 && t.len() - 1 <= 255);
        assert!(std::str::from_utf8(&t[1..]).is_ok(), "The TXT record should be truncated at a UTF-8 character boundary");
        assert_eq!(instance_name("  "), "NexusVL");
        assert!(instance_name(&"é".repeat(40)).len() <= 63, "Instance names should stay within the DNS-SD length limit");
 assert_eq!(instance_name("Sol MacBook Pro"), "Sol MacBook Pro");
    }

 /// mDNSResponder (, ): 
 /// `cargo test -p nexusvl-remote bonjour_registers -- --ignored`, `dns-sd -L "NexusVL " _nexusvl._tcp` TXT
    #[test]
    #[ignore]
    fn bonjour_registers() {
 let a = Advert::register("NexusVL ", 47999, "dGVzdA").unwrap();
        std::thread::sleep(std::time::Duration::from_secs(4));
        drop(a);
    }
}
