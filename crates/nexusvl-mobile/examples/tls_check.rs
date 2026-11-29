//! : MobileCore(), , . 
//! iOS : aarch64-apple-ios-sim, `xcrun simctl spawn <> <> <>` . Android PlatformTlsTest( JVM ). 
//! .mp4 : Rust HTTP 
use nexusvl_mobile::*;

fn main() {
 let dir = std::env::args().nth(1).expect(": tls_check <>");
    let core = MobileCore::new(InitOptions { data_dir: format!("{dir}/data"), downloads_dir: format!("{dir}/dl"), platform: Platform::IosStore, language: "zh-CN".into(), native_lib_dir: None }).unwrap();
 println!(" {}", core.info().tls);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let cases = [
 ("Blender ", "https://download.blender.org/durian/trailer/sintel_trailer-480p.mp4", "pass"),
 ("Let's Encrypt ", "https://valid-isrgrootx1.letsencrypt.org/nexusvl-tls-check.mp4", "tls-ok"),
 // iOS : Apple OCSP , Let's Encrypt OCSP (0.6.2 0.7.1 Apple , ). 
 // Android , PlatformTlsTest
 ("Let's Encrypt ", "https://revoked-isrgrootx1.letsencrypt.org/nexusvl-tls-check.mp4", "info"),
 ("", "https://self-signed.badssl.com/nexusvl-tls-check.mp4", "reject"),
    ];
    let mut bad = 0;
    for (name, url, want) in cases {
        let r = rt.block_on(core.probe(url.into(), None));
        let (ok, why) = match &r {
 Ok(p) => (true, format!("{:?} ", p.size)),
            Err(e) => (false, format!("{} | {}", e.detail().code, e.detail().raw)),
        };
        let cert = why.to_lowercase().contains("certificate");
        let good = match want {
            "info" => true,
            "pass" => ok,
            "tls-ok" => ok || !cert,
            _ => !ok && cert,
        };
        if !good {
            bad += 1;
        }
 println!("{} {name}: {ok}; {why}", if want == "info" { "INFO" } else if good { "OK " } else { "FAIL" });
    }
    println!("{}", if bad == 0 { "TLS CHECK OK" } else { "TLS CHECK FAILED" });
    std::process::exit(if bad == 0 { 0 } else { 1 });
}
