//! Text-to-speech providers. Currently Fish Audio (`api.fish.audio`) and a
//! local OpenAI-compatible server (`tts-server.exe` / audiocpp_server).
//!
//! `synthesize` returns encoded audio bytes (mp3 by default); callers decide
//! where to play/save them. The API key comes from `Settings::tts_api_key`
//! (secrets.json) — it is never logged.

use crate::config::Settings;
use anyhow::{anyhow, Result};
use base64::Engine;
use serde_json::json;
use std::time::Duration;

const FISH_TTS_URL: &str = "https://api.fish.audio/v1/tts";
const DEFAULT_LOCAL_TTS_URL: &str = "http://127.0.0.1:8799";

/// What the provider returns for one synthesis call.
pub struct Speech {
    pub bytes: Vec<u8>,
    /// Mime type from the response (`audio/mpeg`, `audio/wav`, …).
    pub content_type: String,
}

/// Synthesize `text` with the configured provider. Errors are user-facing
/// strings (HTTP status + short reason), never the API key.
pub async fn synthesize(http: &reqwest::Client, s: &Settings, text: &str) -> Result<Speech> {
    let text = text.trim();
    if text.is_empty() {
        anyhow::bail!("nothing to speak");
    }
    match s.tts_provider.trim() {
        "" => anyhow::bail!("text-to-speech is turned off in Settings"),
        "fish" => synthesize_fish(http, s, text).await,
        "local" => synthesize_local(http, s, text).await,
        other => anyhow::bail!("unknown TTS provider: {other}"),
    }
}

async fn synthesize_fish(http: &reqwest::Client, s: &Settings, text: &str) -> Result<Speech> {
    let key = s.tts_api_key.trim();
    if key.is_empty() {
        anyhow::bail!("Fish Audio API key is not set");
    }
    let mut body = json!({
        "text": text,
        "format": "mp3",
        "mp3_bitrate": 128,
        "normalize": true,
    });
    let voice = s.tts_voice.trim();
    if !voice.is_empty() {
        body["reference_id"] = json!(voice);
    }
    let resp = http
        .post(FISH_TTS_URL)
        .timeout(Duration::from_secs(120))
        .bearer_auth(key)
        .json(&body)
        .send()
        .await
        .map_err(|e| anyhow!("Fish Audio request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        let detail = resp.text().await.unwrap_or_default();
        let short: String = detail.chars().take(200).collect();
        anyhow::bail!("Fish Audio HTTP {}: {short}", status.as_u16());
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("audio/mpeg")
        .to_string();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| anyhow!("Fish Audio response failed: {e}"))?
        .to_vec();
    if bytes.is_empty() {
        anyhow::bail!("Fish Audio returned empty audio");
    }
    Ok(Speech { bytes, content_type })
}

/// Local OpenAI-compatible TTS (`tts-server.exe` Qwen3-TTS on :8799, or
/// audiocpp_server higgs_audio_tts on :8798). No API key; the server must
/// already be running. Clone voices are auto-registered from
/// `Settings::tts_voice_ref` (wav + sibling .txt transcript) when missing.
async fn synthesize_local(http: &reqwest::Client, s: &Settings, text: &str) -> Result<Speech> {
    let base = {
        let u = s.tts_local_url.trim();
        let u = if u.is_empty() { DEFAULT_LOCAL_TTS_URL } else { u };
        u.trim_end_matches('/').to_string()
    };
    let voice = {
        let v = s.tts_voice.trim();
        if v.is_empty() { "olga" } else { v }.to_string()
    };

    // Pick the model: explicit setting, else the first advertised by the server.
    let mut model = s.tts_local_model.trim().to_string();
    if model.is_empty() {
        model = local_models(http, &base).await.unwrap_or_else(|| "qwen-base".into());
    }

    ensure_local_voice(http, &base, &voice, s).await;

    let resp = http
        .post(format!("{base}/v1/audio/speech"))
        .timeout(Duration::from_secs(300))
        .json(&json!({
            "model": model,
            "voice": voice,
            "input": text,
            "response_format": "wav",
        }))
        .send()
        .await
        .map_err(|e| {
            anyhow!(
                "local TTS server is not reachable at {base} — start it or pick another provider ({e})"
            )
        })?;
    let status = resp.status();
    if !status.is_success() {
        let detail = resp.text().await.unwrap_or_default();
        let short: String = detail.chars().take(200).collect();
        anyhow::bail!("local TTS HTTP {}: {short}", status.as_u16());
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("audio/wav")
        .to_string();
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| anyhow!("local TTS response failed: {e}"))?
        .to_vec();
    if bytes.is_empty() {
        anyhow::bail!("local TTS returned empty audio");
    }
    Ok(Speech { bytes, content_type })
}

/// First model id advertised by `GET /v1/models`; `None` when unavailable.
async fn local_models(http: &reqwest::Client, base: &str) -> Option<String> {
    let resp = http
        .get(format!("{base}/v1/models"))
        .timeout(Duration::from_secs(10))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let v: serde_json::Value = resp.json().await.ok()?;
    v.get("data")?.as_array()?.first()?;
    v["data"][0]["id"].as_str().map(str::to_string)
}

/// Register `voice` on servers with an in-memory registry (Qwen3-TTS) when it
/// is missing. `tts_voice_ref` points at a wav; the transcript is read from
/// the `.txt` file with the same name next to it. Best-effort: failures are
/// ignored — the speech call reports the real error.
async fn ensure_local_voice(http: &reqwest::Client, base: &str, voice: &str, s: &Settings) {
    let ref_path = std::path::Path::new(s.tts_voice_ref.trim());
    if s.tts_voice_ref.trim().is_empty() || !ref_path.is_file() {
        return;
    }
    let voices_resp = http
        .get(format!("{base}/v1/audio/voices"))
        .timeout(Duration::from_secs(10))
        .send()
        .await;
    let Ok(resp) = voices_resp else { return };
    if !resp.status().is_success() {
        return;
    }
    let Ok(v) = resp.json::<serde_json::Value>().await else { return };
    let known: Vec<String> = v
        .get("voices")
        .and_then(|x| x.as_array())
        .map(|a| {
            a.iter()
                .map(|e| {
                    e.as_str()
                        .map(str::to_string)
                        .or_else(|| e.get("name").and_then(|n| n.as_str()).map(str::to_string))
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    if known.iter().any(|n| n == voice) {
        return;
    }
    let txt_path = ref_path.with_extension("txt");
    let (Ok(wav), Ok(ref_text)) = (
        std::fs::read(ref_path),
        std::fs::read_to_string(&txt_path).map(|t| t.trim().to_string()),
    ) else {
        return;
    };
    let _ = http
        .post(format!("{base}/v1/audio/voices"))
        .timeout(Duration::from_secs(300))
        .json(&json!({
            "name": voice,
            "ref_text": ref_text,
            "wav_b64": base64::engine::general_purpose::STANDARD.encode(&wav),
        }))
        .send()
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_gate_and_empty_text() {
        let s = Settings::default();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let http = crate::net::build_client(&s);
            assert!(synthesize(&http, &s, "hi").await.is_err()); // provider off
            assert!(synthesize(&http, &s, "   ").await.is_err()); // empty
        });
    }
}
