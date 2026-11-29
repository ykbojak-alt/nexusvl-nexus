//! The “AI model”: an OpenAI-compatible endpoint the user sets up themselves (BYOK). Shared by subtitle translation (subtitle.rs) and library categorization (categorize.rs).
//!
//! Only one route, `/chat/completions`: DeepSeek, OpenAI, OpenRouter, Gemini's compatible endpoint and local Ollama / LM Studio all use this format.
//! What differs between services is handled here:
//! - When JSON is wanted, send `response_format: json_object`; some services (LM Studio) reject it, so on a 400 it's dropped and asked again, finding the JSON in the returned text
//! - The thinking level `reasoning_effort` is only sent to DeepSeek (other services' ordinary models return 400 for an unknown parameter)
//! - Images are sent as data URLs (`image_url`, `detail: low`, about 300 tokens each)
//!
//! Prompts shown to the model are English only and don't follow the interface language (docs/I18N.md section 1); when the model should write text for people, the prompt says which language to use (`lang_name`).

use crate::tr;
use anyhow::{anyhow, bail, Context, Result};
use base64::Engine;
use serde::Serialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Llm {
    pub base_url: String,
    pub model: String,
    pub api_key: String,
}

impl Llm {
    /// Only counts as set when both the address and the model are filled in (the key can be empty: local Ollama and LM Studio don't need one)
    pub fn from_settings(s: &crate::Settings) -> Option<Llm> {
        if s.llm_base_url.trim().is_empty() || s.llm_model.trim().is_empty() {
            return None;
        }
        Some(Llm { base_url: s.llm_base_url.trim().into(), model: s.llm_model.trim().into(), api_key: s.llm_api_key.trim().into() })
    }

    /// Accepts `https://api.openai.com/v1`, `http://localhost:11434/v1`, and also an address pointing straight at `/chat/completions`.
    pub fn endpoint(&self) -> String {
        let b = self.base_url.trim().trim_end_matches('/');
        if b.ends_with("/chat/completions") {
            b.to_string()
        } else {
            format!("{b}/chat/completions")
        }
    }

    /// The endpoint's host name (the “will be sent to api.deepseek.com” in the app)
    pub fn host(&self) -> String {
        reqwest::Url::parse(&self.endpoint()).ok().and_then(|u| u.host_str().map(str::to_string)).unwrap_or_else(|| self.base_url.clone())
    }

    /// DeepSeek's official endpoint: understands `reasoning_effort` (none / low / high / max), with thinking on by default
    fn is_deepseek(&self) -> bool {
        self.host().ends_with("deepseek.com")
    }
}

/// Which “service” an address is: scheme, host, port (a missing port means the scheme's default). Unparseable ones are compared as is (leading/trailing whitespace and a trailing / removed)
pub fn origin(url: &str) -> String {
    let t = url.trim().trim_end_matches('/');
    match reqwest::Url::parse(t) {
        Ok(u) => format!("{}://{}:{}", u.scheme(), u.host_str().unwrap_or("").to_ascii_lowercase(), u.port_or_known_default().unwrap_or(0)),
        Err(_) => t.to_string(),
    }
}

/// One part of a message: text or an image
#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    /// A local image file (thumbnail)
    Image(PathBuf),
    /// Ready-made image bytes and type (the small image for connection tests)
    ImageBytes(&'static [u8], &'static str),
}

#[derive(Debug, Clone)]
pub struct Chat {
    pub system: String,
    pub user: Vec<Part>,
    /// Want the model to reply with JSON only
    pub json: bool,
    /// Have the model think first (only useful for services that understand this parameter, see `Llm::is_deepseek`). Off for simple work like filing item by item: cheaper and faster
    pub think: bool,
    pub timeout: Duration,
}

impl Chat {
    pub fn new(system: impl Into<String>, user: Vec<Part>) -> Chat {
        Chat { system: system.into(), user, json: false, think: false, timeout: Duration::from_secs(180) }
    }
    pub fn json(mut self) -> Chat {
        self.json = true;
        self
    }
    pub fn think(mut self, on: bool) -> Chat {
        self.think = on;
        self
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Usage {
    pub prompt: u64,
    pub completion: u64,
}

impl Usage {
    pub fn add(&mut self, o: &Usage) {
        self.prompt += o.prompt;
        self.completion += o.completion;
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub text: String,
    pub usage: Usage,
}

fn mime_of(p: &Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => "image/jpeg",
    }
}

fn image_part(bytes: &[u8], mime: &str) -> Value {
    let b = base64::engine::general_purpose::STANDARD.encode(bytes);
    json!({"type": "image_url", "image_url": {"url": format!("data:{mime};base64,{b}"), "detail": "low"}})
}

fn has_image(parts: &[Part]) -> bool {
    parts.iter().any(|p| !matches!(p, Part::Text(_)))
}

fn content(parts: &[Part]) -> Result<Value> {
    // With text only, send a string (some local services don't accept the array form)
    if !has_image(parts) {
        let t: Vec<&str> = parts.iter().filter_map(|p| if let Part::Text(t) = p { Some(t.as_str()) } else { None }).collect();
        return Ok(json!(t.join("\n")));
    }
    let mut v = vec![];
    for p in parts {
        v.push(match p {
            Part::Text(t) => json!({"type": "text", "text": t}),
            Part::Image(path) => image_part(&std::fs::read(path).with_context(|| tr!("Couldn't read the image: {path}", path = path.display()))?, mime_of(path)),
            Part::ImageBytes(b, m) => image_part(b, m),
        });
    }
    Ok(Value::Array(v))
}

/// The model service returned an error: one sentence by status code (four whole sentences, never fragments, docs/I18N.md 2.3). `status` is kept so the caller can decide whether to retry differently
#[derive(Debug)]
pub struct HttpError {
    pub status: u16,
    pub message: String,
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HttpError {}

fn http_error(code: u16, body: &str) -> HttpError {
    let body: String = body.chars().take(200).collect();
    let message = match code {
        401 | 403 => tr!("The AI model returned error {status}. Check the key in Settings: {body}", status = code, body = body),
        404 => tr!("The AI model returned error {status}. Check the address and model name in Settings: {body}", status = code, body = body),
        429 => tr!("The AI model returned error {status}. Too many requests, or your credit has run out: {body}", status = code, body = body),
        _ => tr!("The AI model returned error {status}: {body}", status = code, body = body),
    };
    HttpError { status: code, message }
}

/// Ask once. When JSON is wanted and the service rejects `response_format` (a 400), drop it and ask again
pub async fn chat(http: &reqwest::Client, llm: &Llm, c: &Chat) -> Result<Reply> {
    match send(http, llm, c, c.json).await {
        Err(e) if c.json && e.downcast_ref::<HttpError>().is_some_and(|h| h.status == 400) => send(http, llm, c, false).await,
        r => r,
    }
}

async fn send(http: &reqwest::Client, llm: &Llm, c: &Chat, json_format: bool) -> Result<Reply> {
    let mut body = json!({
        "model": llm.model,
        "stream": false,
        "messages": [
            {"role": "system", "content": c.system},
            {"role": "user", "content": content(&c.user)?}
        ]
    });
    if !c.think {
        body["temperature"] = json!(0.2);
    }
    if json_format {
        body["response_format"] = json!({"type": "json_object"});
    }
    if llm.is_deepseek() {
        body["reasoning_effort"] = json!(if c.think { "low" } else { "none" });
    }
    let mut r = http.post(llm.endpoint()).timeout(c.timeout).json(&body);
    if !llm.api_key.is_empty() {
        r = r.bearer_auth(&llm.api_key);
    }
    let resp = r.send().await.map_err(|e| anyhow!(tr!("Couldn't reach the AI model: {error}", error = e)))?;
    let status = resp.status();
    if !status.is_success() {
        let t = resp.text().await.unwrap_or_default();
        return Err(http_error(status.as_u16(), &t).into());
    }
    let v: Value = resp.json().await.context(tr!("Couldn't read the AI model's response"))?;
    let text = v["choices"][0]["message"]["content"].as_str().ok_or_else(|| anyhow!(tr!("The AI model returned nothing")))?.to_string();
    let u = &v["usage"];
    Ok(Reply { text, usage: Usage { prompt: u["prompt_tokens"].as_u64().unwrap_or(0), completion: u["completion_tokens"].as_u64().unwrap_or(0) } })
}

/// Pull a JSON object out of the model's reply text: tolerating code-fence wrapping and extra words before and after
pub fn parse_json(text: &str) -> Result<Value> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        if v.is_object() {
            return Ok(v);
        }
    }
    let (Some(a), Some(b)) = (t.find('{'), t.rfind('}')) else { bail!(tr!("The AI model's reply wasn't in the expected format")) };
    if b <= a {
        bail!(tr!("The AI model's reply wasn't in the expected format"));
    }
    serde_json::from_str(&t[a..=b]).map_err(|_| anyhow!(tr!("The AI model's reply wasn't in the expected format")))
}

/// Ask once and parse as JSON
pub async fn chat_json(http: &reqwest::Client, llm: &Llm, c: &Chat) -> Result<(Value, Usage)> {
    let r = chat(http, llm, c).await?;
    Ok((parse_json(&r.text)?, r.usage))
}

/// Prompt hint: when saying "write in a certain language", use the English name
pub fn lang_name(l: crate::i18n::Lang) -> &'static str {
    use crate::i18n::Lang;
    match l {
        Lang::En => "English",
        Lang::Ja => "Japanese",
        Lang::Ko => "Korean",
        Lang::Es => "Spanish",
        Lang::Fr => "French",
        Lang::De => "German",
        Lang::Ru => "Russian",
    }
}

/// The small image for connection tests: a 64×64 solid red PNG
const RED_PNG: &[u8] = include_bytes!("../assets/llm-test-red.png");

#[derive(Debug, Clone, Serialize)]
pub struct TestResult {
    /// Whether it can see: send a small red image and ask its color; only a correct answer counts
    pub vision: bool,
    pub ms: u64,
}

/// The “Test connection” in Settings: first ask for a JSON-only reply, then send a small red image and ask its color
pub async fn test(http: &reqwest::Client, llm: &Llm) -> Result<TestResult> {
    let t0 = std::time::Instant::now();
    let c = Chat::new("You are a connection test. Reply with JSON only.", vec![Part::Text("Reply with {\"ok\": true}".into())]).json();
    let mut c = c;
    c.timeout = Duration::from_secs(60);
    chat(http, llm, &c).await?;
    let ms = t0.elapsed().as_millis() as u64;
    let mut img = Chat::new(
        "You look at an image and name its main color. Reply with JSON only.",
        vec![Part::Text("What is the main color of this image? Reply with {\"color\": \"<one English word>\"}".into()), Part::ImageBytes(RED_PNG, "image/png")],
    )
    .json();
    img.timeout = Duration::from_secs(60);
    let vision = match chat(http, llm, &img).await {
        Ok(r) => says_red(&r.text),
        Err(e) => {
            tracing::info!("The image test didn't pass: {e}");
            false
        }
    };
    Ok(TestResult { vision, ms })
}

/// Whether the image test answered correctly: `color` in the returned JSON is red. When it isn't JSON, look for the word red in the whole text.
/// Compare by word, not by substring: the shared in “I can't see the image you shared” doesn't count
fn says_red(text: &str) -> bool {
    let has_word = |s: &str| s.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.eq_ignore_ascii_case("red"));
    match parse_json(text) {
        Ok(v) => v["color"].as_str().is_some_and(has_word),
        Err(_) => has_word(text),
    }
}

#[cfg(test)]
pub(crate) mod testkit {
    //! A fake OpenAI-compatible service: replies with what `reply` returns for the request received, recording each request's JSON
    use std::sync::{Arc, Mutex};

    pub type Handler = Arc<dyn Fn(&serde_json::Value) -> (u16, String) + Send + Sync>;

    pub async fn serve(reply: Handler) -> (String, Arc<Mutex<Vec<serde_json::Value>>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(vec![]));
        let s2 = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = l.accept().await else { break };
                let reply = reply.clone();
                let seen = s2.clone();
                tokio::spawn(async move {
                    let mut buf = vec![];
                    let mut tmp = [0u8; 65536];
                    // Read the request headers and a body as long as Content-Length
                    let body = loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        let text = String::from_utf8_lossy(&buf).to_string();
                        if let Some(i) = text.find("\r\n\r\n") {
                            let len = text[..i].lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))).unwrap_or(0);
                            if buf.len() >= i + 4 + len {
                                break buf[i + 4..i + 4 + len].to_vec();
                            }
                        }
                    };
                    let v: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
                    seen.lock().unwrap().push(v.clone());
                    let (code, text) = reply(&v);
                    let out = if code == 200 {
                        serde_json::json!({"choices": [{"message": {"content": text}}], "usage": {"prompt_tokens": 100, "completion_tokens": 20}}).to_string()
                    } else {
                        text
                    };
                    let resp = format!("HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{out}", out.len());
                    let _ = sock.write_all(resp.as_bytes()).await;
                });
            }
        });
        (format!("http://127.0.0.1:{port}/v1"), seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn json_from_messy_reply() {
        assert_eq!(parse_json("{\"a\": 1}").unwrap()["a"], 1);
        assert_eq!(parse_json("```json\n{\"a\": 2}\n```").unwrap()["a"], 2);
        assert_eq!(parse_json("Here you go:\n{\"items\": [{\"id\": 3}]}\nDone.").unwrap()["items"][0]["id"], 3);
        assert!(parse_json("no json here").is_err());
        assert!(parse_json("} {").is_err());
    }

    #[test]
    fn endpoint_and_host() {
        let l = Llm { base_url: "https://api.deepseek.com/".into(), model: "m".into(), api_key: String::new() };
        assert_eq!(l.endpoint(), "https://api.deepseek.com/chat/completions");
        assert_eq!(l.host(), "api.deepseek.com");
        assert!(l.is_deepseek());
        let l = Llm { base_url: "http://localhost:11434/v1/chat/completions".into(), model: "m".into(), api_key: String::new() };
        assert_eq!(l.endpoint(), "http://localhost:11434/v1/chat/completions");
        assert!(!l.is_deepseek());
        let s = crate::Settings { llm_base_url: " ".into(), llm_model: "x".into(), ..Default::default() };
        assert!(Llm::from_settings(&s).is_none());
    }

    /// The service rejects response_format (a 400): drop it and ask again; the thinking level is only sent to DeepSeek; images go as data URLs
    #[tokio::test]
    async fn retries_without_json_format_and_sends_images() {
        let (url, seen) = testkit::serve(Arc::new(|v: &Value| {
            if v.get("response_format").is_some() {
                (400, "{\"error\": \"response_format.type must be json_schema\"}".into())
            } else {
                (200, "sure: {\"color\": \"Red\"}".into())
            }
        }))
        .await;
        let llm = Llm { base_url: url, model: "local".into(), api_key: String::new() };
        let http = reqwest::Client::new();
        let r = test(&http, &llm).await.unwrap();
        assert!(r.vision);
        let seen = seen.lock().unwrap();
        // Once for text (400), again without response_format, and twice the same for the image
        assert_eq!(seen.len(), 4);
        assert!(seen.iter().all(|v| v.get("reasoning_effort").is_none()), "the thinking level isn't sent to non-DeepSeek services");
        let img = &seen[3]["messages"][1]["content"];
        assert!(img[1]["image_url"]["url"].as_str().unwrap().starts_with("data:image/png;base64,"));
        assert_eq!(seen[0]["messages"][1]["content"], "Reply with {\"ok\": true}", "a string is sent when there's only text");
    }

    /// Models that can't see images often reply “I can't see the image you sent”: the shared or colored in it must not count as answering red
    #[test]
    fn vision_answer_must_say_red() {
        assert!(says_red("{\"color\": \"Red\"}"));
        assert!(says_red("sure: {\"color\": \"bright red\"}"));
        assert!(says_red("The main color is red."));
        assert!(!says_red("I can't see the image you shared."));
        assert!(!says_red("{\"color\": \"unknown\", \"note\": \"no image was shared\"}"));
        assert!(!says_red("I'm unable to view images; they aren't rendered for me."));
    }

    #[tokio::test]
    async fn error_messages_by_status() {
        let (url, _) = testkit::serve(Arc::new(|_: &Value| (401, "{\"error\": \"bad key\"}".into()))).await;
        let llm = Llm { base_url: url, model: "m".into(), api_key: "sk-x".into() };
        let e = chat(&reqwest::Client::new(), &llm, &Chat::new("s", vec![Part::Text("u".into())])).await.unwrap_err();
        assert_eq!(e.downcast_ref::<HttpError>().unwrap().status, 401);
        assert!(e.to_string().contains("key"), "{e}");
    }
}
