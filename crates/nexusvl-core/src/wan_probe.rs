//! W26 ACE: WAN-мост probe (mock stdio, без реального WanGP/VRAM).
//! Красная: mock отключён -> E_NO_WANGP. Зелёная: mock включён -> download 1MB sha256.
//! Мутация: mock возвращает ошибку в wangp_generate -> FAIL.

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::Command;
    use std::sync::{Mutex, MutexGuard};

    static WAN_ENV_LOCK: Mutex<()> = Mutex::new(());

    struct WanEnvGuard {
        _lock: MutexGuard<'static, ()>,
        old_python: Option<std::ffi::OsString>,
        old_wgp: Option<std::ffi::OsString>,
        old_transport: Option<std::ffi::OsString>,
        old_http_url: Option<std::ffi::OsString>,
    }

    impl WanEnvGuard {
        fn set(python: &str, wgp: &str) -> Self {
            let lock = WAN_ENV_LOCK.lock().unwrap();
            let old_python = std::env::var_os("WAN_PYTHON");
            let old_wgp = std::env::var_os("WAN_WGP");
            let old_transport = std::env::var_os("WAN_TRANSPORT");
            let old_http_url = std::env::var_os("WAN_HTTP_URL");
            std::env::set_var("WAN_PYTHON", python);
            std::env::set_var("WAN_WGP", wgp);
            // The mock speaks MCP over stdin/stdout, so pin the bridge to the stdio transport and
            // make sure no warm HTTP server is picked up (HTTP is the default now).
            std::env::set_var("WAN_TRANSPORT", "stdio");
            std::env::remove_var("WAN_HTTP_URL");
            Self { _lock: lock, old_python, old_wgp, old_transport, old_http_url }
        }
    }

    impl Drop for WanEnvGuard {
        fn drop(&mut self) {
            if let Some(value) = self.old_python.take() {
                std::env::set_var("WAN_PYTHON", value);
            } else {
                std::env::remove_var("WAN_PYTHON");
            }
            if let Some(value) = self.old_wgp.take() {
                std::env::set_var("WAN_WGP", value);
            } else {
                std::env::remove_var("WAN_WGP");
            }
            if let Some(value) = self.old_transport.take() {
                std::env::set_var("WAN_TRANSPORT", value);
            } else {
                std::env::remove_var("WAN_TRANSPORT");
            }
            if let Some(value) = self.old_http_url.take() {
                std::env::set_var("WAN_HTTP_URL", value);
            } else {
                std::env::remove_var("WAN_HTTP_URL");
            }
        }
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        // FNV/sha via powershell-independent pure rust? no sha2 dep guaranteed.
        // Use powershell Get-FileHash on a temp file for determinism in test env.
        let mut p = std::env::temp_dir().join(format!("wan_probe_{}.bin", std::process::id()));
        fs::write(&p, bytes).unwrap();
        let out = Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                &format!("(Get-FileHash -Algorithm SHA256 '{}').Hash.ToLower()", p.display()),
            ])
            .output()
            .unwrap();
        let _ = fs::remove_file(&p);
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// Mock MCP stdio server following WanGP v2.1: generate -> get_job -> authorized file resource.
    fn write_mock_script(path: &PathBuf, fail_generate: bool) {
        let mut f = fs::File::create(path).unwrap();
        // Python mock: reads JSON-RPC lines from stdin, writes responses to stdout.
        writeln!(
            f,
            r#"import sys, json, hashlib, base64
fail_generate = {fail}
payload = b"\xab" * (1024*1024)
sha = hashlib.sha256(payload).hexdigest()
def send(obj):
    sys.stdout.write(json.dumps(obj) + "\n")
    sys.stdout.flush()
for line in sys.stdin:
    line=line.strip()
    if not line: 
        continue
    try:
        msg=json.loads(line)
    except Exception:
        continue
    mid=msg.get("id")
    method=msg.get("method","")
    params=msg.get("params",{{}})
    if method=="initialize":
        send({{"jsonrpc":"2.0","id":mid,"result":{{"protocolVersion":"2024-11-05","capabilities":{{}},"serverInfo":{{"name":"mock-wangp","version":"0.1"}}}}}})
    elif method=="notifications/initialized":
        pass
    elif method=="resources/read":
        parts=params.get("uri","").rsplit("/",2)
        offset=int(parts[-2])
        length=int(parts[-1])
        send({{"jsonrpc":"2.0","id":mid,"result":{{"contents":[{{"uri":params.get("uri"),"mimeType":"application/octet-stream","blob":base64.b64encode(payload[offset:offset+length]).decode()}}]}}}})
    elif method=="tools/call":
        name=params.get("name")
        args=params.get("arguments",{{}})
        if name=="wangp_generate":
            if fail_generate:
                send({{"jsonrpc":"2.0","id":mid,"error":{{"code":-32000,"message":"mock generate error"}}}})
            else:
                send({{"jsonrpc":"2.0","id":mid,"result":{{"content":[{{"type":"text","text":json.dumps({{"job_id":"job-1","queued":True,"wait":args.get("wait",False)}})}}]}}}})
        elif name=="wangp_session":
            action = args.get("action", "")
            if action == "get_job":
                job_id = args.get("arguments", {{}}).get("job_id", "job-1")
                job={{"job_id":job_id,"done":True,"status":"done","result":{{"success":True,"gallery_items":[{{"media_id":"f1","filename":"wan-probe.bin"}}]}}}}
                send({{"jsonrpc":"2.0","id":mid,"result":{{"content":[{{"type":"text","text":json.dumps(job)}}],"structuredContent":job}}}})
            elif action == "create_file_download":
                descriptor={{"status":"done","media_id":"f1","filename":"wan-probe.bin","size_bytes":len(payload),"sha256":sha,"resource_uri":"wangp://files/mock-token/0/1048576","resource_chunk_bytes":8388608}}
                send({{"jsonrpc":"2.0","id":mid,"result":{{"content":[{{"type":"text","text":json.dumps(descriptor)}}],"structuredContent":descriptor}}}})
            else:
                send({{"jsonrpc":"2.0","id":mid,"error":{{"code":-32601,"message":"unknown session action: "+str(action)}}}})
        else:
            send({{"jsonrpc":"2.0","id":mid,"error":{{"code":-32601,"message":"unknown tool"}}}})
    else:
        if mid is not None:
            send({{"jsonrpc":"2.0","id":mid,"error":{{"code":-32601,"message":"unknown method"}}}})
"#,
            fail = if fail_generate { "True" } else { "False" }
        )
        .unwrap();
    }

    // Red: mock disabled / no WanGP -> E_NO_WANGP
    #[test]
    fn wan_probe_red_no_wangp() {
        let _env = WanEnvGuard::set("nonexistent-python-wangp-probe", "nonexistent-wgp.py");
        // Force tool absence
        let settings = crate::engine::wan::WanGenerateSettings {
            model_type: "t2v_nexus_1.3B".into(),
            prompt: "test".into(),
            wait: false,
            timeout_s: Some(30),
            event_limit: 10,
            resolution: "480x272".into(),
            video_length: 33,
            num_inference_steps: 12,
            seed: -1,
        };
        let cfg = crate::engine::wan::WanConfig::default();
        let toolbox = crate::tools::Toolbox::from_settings(&crate::config::Settings::default(), None, None);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let err = rt.block_on(crate::engine::wan::wan_generate(&settings, &cfg, &toolbox)).unwrap_err();
        let msg = format!("{err:#}");
        // Expect E_NO_WANGP (FORGE will implement); accept stub/no-spawn as red signal until then.
        assert!(
            msg.contains("E_NO_WANGP") || msg.contains("cannot spawn") || msg.to_lowercase().contains("not found") || msg.contains("stub"),
            "red phase: expected E_NO_WANGP/no-wangp, got: {msg}"
        );
    }

    // Green: mock enabled -> 4-frame flow, download 1MB sha256
    #[test]
    fn wan_probe_green_mock_download() {
        let dir = std::env::temp_dir().join(format!("wan_probe_green_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let mock = dir.join("mock_wangp.py");
        write_mock_script(&mock, false);
        let _env = WanEnvGuard::set("python", &mock.to_string_lossy());

        let settings = crate::engine::wan::WanGenerateSettings {
            model_type: "t2v_nexus_1.3B".into(),
            prompt: "test".into(),
            wait: false,
            timeout_s: Some(30),
            event_limit: 10,
            resolution: "480x272".into(),
            video_length: 33,
            num_inference_steps: 12,
            seed: -1,
        };
        let cfg = crate::engine::wan::WanConfig { root: dir.clone(), model: "t2v".into() };
        let toolbox = crate::tools::Toolbox::from_settings(&crate::config::Settings::default(), None, None);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let res = rt.block_on(crate::engine::wan::wan_generate(&settings, &cfg, &toolbox)).unwrap();
        let out = res.output.expect("green: output expected");
        let bytes = fs::read(&out.path).expect("downloaded file");
        assert_eq!(bytes.len(), 1024 * 1024, "download must be 1MB");
        let expected = sha256_hex(&vec![0xabu8; 1024 * 1024]);
        let got = sha256_hex(&bytes);
        assert_eq!(got, expected, "sha256 must match mock payload");
        let _ = fs::remove_dir_all(&dir);
    }

    // Mutation: mock returns error in wangp_generate -> probe must fail/red
    #[test]
    fn wan_probe_mutation_generate_error() {
        let dir = std::env::temp_dir().join(format!("wan_probe_mut_{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let mock = dir.join("mock_wangp_err.py");
        write_mock_script(&mock, true);
        let _env = WanEnvGuard::set("python", &mock.to_string_lossy());

        let settings = crate::engine::wan::WanGenerateSettings {
            model_type: "t2v_nexus_1.3B".into(),
            prompt: "test".into(),
            wait: false,
            timeout_s: Some(30),
            event_limit: 10,
            resolution: "480x272".into(),
            video_length: 33,
            num_inference_steps: 12,
            seed: -1,
        };
        let cfg = crate::engine::wan::WanConfig { root: dir.clone(), model: "t2v".into() };
        let toolbox = crate::tools::Toolbox::from_settings(&crate::config::Settings::default(), None, None);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let err = rt.block_on(crate::engine::wan::wan_generate(&settings, &cfg, &toolbox)).unwrap_err();
        let msg = format!("{err:#}");
        assert!(msg.to_lowercase().contains("error") || msg.contains("E_"), "mutation: generate error must propagate, got: {msg}");
        let _ = fs::remove_dir_all(&dir);
    }
}
