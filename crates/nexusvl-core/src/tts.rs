//! Text-to-speech providers. Currently Fish Audio (`api.fish.audio`).
//!
//! `synthesize` returns encoded audio bytes (mp3 by default); callers decide
//! where to play/save them. The API key comes from `Settings::tts_api_key`
//! (secrets.json) — it is never logged.

use crate::config::Settings;
use anyhow::{anyhow, Result};
use serde_json::json;
use std::time::Duration;

const FISH_TTS_URL: &str = "https://api.fish.audio/v1/tts";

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
