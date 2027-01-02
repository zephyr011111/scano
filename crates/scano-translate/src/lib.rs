#![forbid(unsafe_code)]
mod cloud;
pub use cloud::*;
use async_trait::async_trait;
use reqwest::Client;
use scano_core::config::TranslateProfile;
use serde_json::{Value, json};
use std::{sync::Arc,time::Duration};

mod bing;
mod dict;
pub mod edge_tts;
mod extra;
pub use bing::BingFreeTranslator;
pub use dict::{
    CambridgeDictClient, DictEntry, DictSource, EcdictClient, YoudaoDictClient,
    default_ecdict_path, lookup_dict,
};
pub use edge_tts::EdgeTtsClient;
pub use extra::*;

#[derive(Debug,thiserror::Error)]
pub enum TranslateError {
    #[error(transparent)]
    Http(#[from] reqwest::Error),
    #[error("Invalid response from {0}")]
    Invalid(&'static str),
    #[error("Profile unavailable: {0}")]
    Unavailable(String),
    #[error("Bing requires captcha verification")]
    Captcha,
    #[error(transparent)]
    Task(#[from] tokio::task::JoinError),
    #[error("{0}")]
    Message(String),
}

#[derive(Clone,Debug)]
pub struct TranslateRequest {
    pub texts: Vec<String>,
    pub from: String,
    pub to: String,
}

#[derive(Debug,Default)]
pub struct TranslateResponse {
    pub translations: Vec<String>,
    pub detected_source_lang: Option<String>,
    pub provider_id: String,
    pub provider_name: String,
}

type Response = Result<TranslateResponse, TranslateError>;

#[async_trait]
pub trait Translator: Send + Sync {
    async fn translate(&self, request: &TranslateRequest) -> Response;
}

pub use scano_cloud_auth::apply_proxy;

pub fn validate_proxy_url(url: &str) -> bool {
    let trimmed = url.trim();
    trimmed.is_empty() || reqwest::Proxy::all(trimmed).is_ok()
}

/// Downloads short dictionary pronunciation audio bytes (bounded to 2 MiB) using the active proxy.
pub async fn fetch_audio_bytes(url: &str) -> Option<Vec<u8>> {
    const MAX_BYTES: usize = 2 * 1024 * 1024;
    let client = apply_proxy(Client::builder().timeout(Duration::from_secs(6)))
        .build()
        .ok()?;
    let mut resp = client.get(url).send().await.ok()?.error_for_status().ok()?;
    if resp.content_length().is_some_and(|n| n > MAX_BYTES as u64) {
        return None;
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if buf.len() + chunk.len() > MAX_BYTES {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    (!buf.is_empty()).then_some(buf)
}

pub(crate) fn url_encode(s: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Runs per-paragraph translation concurrently for all non-empty items, preserving
/// original indices, whitespace-only entries verbatim, and selecting the first
/// detected source language in input order (independent of completion order).
pub(crate) async fn translate_concurrent<F, Fut>(
    texts: &[String],
    mut f: F,
) -> Result<(Vec<String>, Option<String>), TranslateError>
where
    F: FnMut(String) -> Fut,
    Fut: std::future::Future<Output = Result<(String, Option<String>), TranslateError>> + Send + 'static,
{
    let mut set = tokio::task::JoinSet::new();
    for (i, s) in texts.iter().enumerate() {
        if s.trim().is_empty() {
            continue;
        }
        let fut = f(s.clone());
        set.spawn(async move {
            let (translated, lang) = fut.await?;
            Ok::<_, TranslateError>((i, translated, lang))
        });
    }
    let mut results = texts.to_vec();
    let mut detected_by_idx: Vec<Option<String>> = vec![None; texts.len()];
    while let Some(res) = set.join_next().await {
        let (i, translated, lang) = res??;
        results[i] = translated;
        detected_by_idx[i] = lang;
    }
    let detected = detected_by_idx.into_iter().flatten().next();
    Ok((results, detected))
}

fn client() -> reqwest::ClientBuilder {
    apply_proxy(Client::builder().timeout(Duration::from_secs(8)).user_agent("Scano/0.1"))
}

fn response(id: &str, name: &str) -> TranslateResponse {
    TranslateResponse {
        provider_id: id.into(), provider_name: name.into(), ..Default::default()
    }
}

const GOOGLE_RPC_URL: &str = "https://translate.google.com/_/TranslateWebserverUi/data/batchexecute";
const GOOGLE_RPC_ID: &str = "MkEWBc";

pub struct GoogleFreeTranslator(Client);

fn google_lang(code: &str) -> &str {
    match code {
        "zh-CHS" | "zh-Hans" | "zh" => "zh-CN",
        "zh-CHT" | "zh-Hant" => "zh-TW",
        other => other,
    }
}

#[cfg(test)]
fn google_result(v: &Value) -> Result<(String, Option<String>), TranslateError> {
    let mut text = String::new();
    for segment in v[0].as_array().ok_or(TranslateError::Invalid("Google"))? {
        if let Some(s) = segment[0].as_str() { text.push_str(s); }
    }
    if text.trim().is_empty() { return Err(TranslateError::Invalid("Google")); }
    Ok((text, v[2].as_str().map(String::from)))
}

fn is_no_space_google_target(tl: &str) -> bool {
    tl.starts_with("zh")
        || tl.starts_with("ja")
        || tl.starts_with("yue")
        || tl.starts_with("th")
        || tl.starts_with("lo")
        || tl.starts_with("km")
        || tl.starts_with("my")
}

fn push_google_piece(translated: &mut String, piece: &str, no_space_target: bool) {
    if piece.is_empty() {
        return;
    }
    if !translated.is_empty() {
        let prev = translated.chars().last();
        let next = piece.chars().next();
        let need_space = match (prev, next) {
            (Some(p), Some(n)) if p.is_whitespace() || n.is_whitespace() => false,
            (Some(p), Some(n)) if no_space_target => {
                // Keep spaces between adjacent ASCII alphanumeric tokens (e.g. "Visual Studio").
                p.is_ascii_alphanumeric() && n.is_ascii_alphanumeric()
            }
            (Some(p), Some(n)) => {
                let no_space_before = matches!(
                    n,
                    ',' | '.' | '!' | '?' | ';' | ':' | ')' | ']' | '}' | '%' | '»' | '”' | '’'
                        | '、' | '。' | '，' | '！' | '？' | '；' | '：' | '）' | '】' | '」' | '』'
                );
                let no_space_after = matches!(
                    p,
                    '(' | '[' | '{' | '«' | '“' | '’' | '\'' | '-' | '–'
                        | '（' | '【' | '「' | '『'
                );
                !(no_space_before || no_space_after)
            }
            _ => false,
        };
        if need_space {
            translated.push(' ');
        }
    }
    translated.push_str(piece);
}

fn google_rpc_result(raw: &str, target_lang: &str) -> Result<(String, Option<String>), TranslateError> {
    let tl = target_lang.to_ascii_lowercase();
    let no_space_target = is_no_space_google_target(&tl);
    for line in raw.lines() {
        let batch = line.trim();
        if !batch.starts_with("[[") {
            continue;
        }
        let Ok(Value::Array(entries)) = serde_json::from_str::<Value>(batch) else {
            continue;
        };
        let Some(reply) = entries.iter().find(|entry| {
            entry.get(0).and_then(Value::as_str) == Some("wrb.fr")
                && entry.get(1).and_then(Value::as_str) == Some(GOOGLE_RPC_ID)
        }) else {
            continue;
        };
        let Some(inner_str) = reply.get(2).and_then(Value::as_str) else {
            continue;
        };
        let inner: Value = serde_json::from_str(inner_str).map_err(|_| TranslateError::Invalid("Google"))?;
        let detected = inner
            .pointer("/0/2")
            .or_else(|| inner.pointer("/2"))
            .and_then(Value::as_str)
            .map(String::from);
        let result = inner.pointer("/1/0/0").ok_or(TranslateError::Invalid("Google"))?;
        let mut translated = String::new();
        if let Some(segments) = result.get(5).and_then(Value::as_array) {
            for seg in segments {
                let Some(piece) = seg.get(0).and_then(Value::as_str) else {
                    continue;
                };
                push_google_piece(&mut translated, piece, no_space_target);
            }
        } else if let Some(s) = result.get(0).and_then(Value::as_str) {
            translated.push_str(s);
        }
        let trimmed = translated.trim();
        if !trimmed.is_empty() {
            return Ok((trimmed.to_owned(), detected));
        }
    }
    Err(TranslateError::Invalid("Google"))
}

impl GoogleFreeTranslator {
    pub fn new() -> Result<Self, TranslateError> { Ok(Self(client().build()?)) }
}

#[async_trait]
impl Translator for GoogleFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("google", "Google");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let from = if r.from.trim().is_empty() {
            "auto"
        } else {
            google_lang(r.from.trim())
        };
        let to = google_lang(r.to.trim());
        let (results, detected) = translate_concurrent(&r.texts, |text| {
            let http = self.0.clone();
            let from = from.to_owned();
            let to = to.to_owned();
            async move {
                let inner = json!([[text, from, to, true], [Value::Null]]).to_string();
                let freq = json!([[[GOOGLE_RPC_ID, inner, Value::Null, "generic"]]]).to_string();
                let resp = http
                    .post(GOOGLE_RPC_URL)
                    .query(&[("rpcids", GOOGLE_RPC_ID), ("hl", "en"), ("rt", "c")])
                    .form(&[("f.req", freq.as_str())])
                    .send()
                    .await?;
                if resp.status().as_u16() == 429 {
                    return Err(TranslateError::Message(
                        "Google 翻译请求被限流（HTTP 429），请稍后再试".into(),
                    ));
                }
                let raw = resp.error_for_status()?.text().await?;
                google_rpc_result(&raw, &to)
            }
        })
        .await?;
        out.translations = results;
        out.detected_source_lang = detected;
        Ok(out)
    }
}

pub const DEFAULT_LLM_PROMPT: &str = "You are a professional translator. Translate the following text from {from} to {to}. Only output the translation, nothing else. Do not add explanations or notes.";

pub struct OpenAiCompatTranslator {
    http: Client,
    endpoint: String,
    api_key: String,
    model: String,
    system_prompt: String,
}

pub(crate) fn llm_lang_name(code: &str) -> String {
    let trimmed = code.trim();
    match trimmed.to_ascii_lowercase().replace('_', "-").as_str() {
        "" | "auto" | "detect" => "the automatically detected source language".into(),
        "zh" | "zh-cn" | "zh-chs" | "zh-hans" => "Simplified Chinese".into(),
        "zh-tw" | "zh-cht" | "zh-hant" => "Traditional Chinese (Taiwan)".into(),
        "zh-hk" => "Traditional Chinese (Hong Kong)".into(),
        "yue" => "Cantonese".into(),
        "en" => "English".into(),
        "en-us" => "American English".into(),
        "en-gb" => "British English".into(),
        "ja" | "ja-jp" => "Japanese".into(),
        "ko" | "ko-kr" => "Korean".into(),
        "fr" | "fr-fr" => "French".into(),
        "de" | "de-de" => "German".into(),
        "es" | "es-es" => "Spanish".into(),
        "ru" | "ru-ru" => "Russian".into(),
        "pt" => "Portuguese".into(),
        "pt-pt" => "European Portuguese".into(),
        "pt-br" => "Brazilian Portuguese".into(),
        "it" | "it-it" => "Italian".into(),
        "ar" | "ar-sa" => "Arabic".into(),
        "th" | "th-th" => "Thai".into(),
        "vi" | "vi-vn" => "Vietnamese".into(),
        "id" | "id-id" => "Indonesian".into(),
        "nl" | "nl-nl" => "Dutch".into(),
        "tr" | "tr-tr" => "Turkish".into(),
        "hi" | "hi-in" => "Hindi".into(),
        "uk" | "uk-ua" => "Ukrainian".into(),
        "pl" | "pl-pl" => "Polish".into(),
        _ => trimmed.to_owned(),
    }
}

pub(crate) fn render_llm_prompt(base: &str, from: &str, to: &str) -> String {
    let from_name = llm_lang_name(from);
    let to_name = llm_lang_name(to);
    let has_from = base.contains("{from}");
    let has_to = base.contains("{to}");
    if has_from && has_to {
        base.replace("{from}", &from_name).replace("{to}", &to_name)
    } else if has_from {
        format!(
            "{}\nTranslate into {to_name}.",
            base.replace("{from}", &from_name)
        )
    } else if has_to {
        base.replace("{to}", &to_name)
    } else {
        format!("{base}\nTranslate from {from_name} to {to_name}.")
    }
}

fn content(v: &Value) -> Result<&str, TranslateError> {
    if v.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length") {
        return Err(TranslateError::Message(
            "OpenAI 响应被截断（finish_reason=length）".into(),
        ));
    }
    v.pointer("/choices/0/message/content")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(TranslateError::Invalid("OpenAI"))
}

fn array(text: &str, count: usize) -> Option<Vec<String>> {
    let text = text.trim();
    let raw = text
        .strip_prefix("```json")
        .or_else(|| text.strip_prefix("```"))
        .and_then(|s| s.trim().strip_suffix("```"))
        .map(str::trim)
        .unwrap_or(text);
    serde_json::from_str::<Vec<String>>(raw)
        .ok()
        .filter(|a| a.len() == count && a.iter().all(|s| !s.trim().is_empty()))
}

impl OpenAiCompatTranslator {
    pub fn new(base_url: &str, api_key: String, model: String, system_prompt: String)
        -> Result<Self, TranslateError> {
        Ok(Self { http: client().build()?,
            endpoint: format!("{}/chat/completions",base_url.trim_end_matches('/')),
            api_key, model, system_prompt })
    }

    async fn complete(&self, r: &TranslateRequest, input: Value, format: &str)
        -> Result<String,TranslateError> {
        let base = if self.system_prompt.trim().is_empty() {
            DEFAULT_LLM_PROMPT
        } else {
            self.system_prompt.as_str()
        };
        let rendered = render_llm_prompt(base, &r.from, &r.to);
        let prompt = if format.is_empty() {
            rendered
        } else {
            format!("{rendered}\n{format}")
        };
        let mut req = self.http.post(&self.endpoint);
        if !self.api_key.is_empty() { req = req.bearer_auth(&self.api_key); }
        let v = req.json(&json!({"model":self.model,"messages":[
            {"role":"system","content":prompt},{"role":"user","content":input}
        ]})).send().await?.error_for_status()?.json().await?;
        Ok(content(&v)?.to_owned())
    }
}

#[async_trait]
impl Translator for OpenAiCompatTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("openai","OpenAI Compatible");
        if r.texts.is_empty() { return Ok(out); }
        let batch = self.complete(r,Value::String(json!(r.texts).to_string()),
            "Return only a JSON array of translated strings, one per input, in order.").await;
        match batch {
            Ok(text) => if let Some(parts) = array(&text,r.texts.len()) {
                out.translations = parts;
                return Ok(out);
            },
            Err(TranslateError::Invalid(_)) => (),
            Err(e) => return Err(e),
        }
        for text in &r.texts {
            let translated = if text.trim().is_empty() { text.clone() } else {
                self.complete(r,json!(text),"Return only the translation.").await?
            };
            out.translations.push(translated);
        }
        Ok(out)
    }
}

#[derive(Default)]
pub struct TranslateRouter(Vec<(TranslateProfile, Arc<dyn Translator>)>);

async fn run(id: &str, engine: &dyn Translator, r: &TranslateRequest) -> Response {
    let mut out = engine.translate(r).await?;
    if out.translations.len() != r.texts.len() {
        return Err(TranslateError::Invalid("translation count"));
    }
    out.provider_id = id.into();
    Ok(out)
}

impl TranslateRouter {
    pub fn register(&mut self, profile: TranslateProfile, translator: Arc<dyn Translator>) {
        self.0.push((profile,translator));
    }

    pub async fn translate_with_fallback(&self, r: &TranslateRequest) -> Response {
        let mut last = TranslateError::Unavailable("no profiles".into());
        for (p,t) in &self.0 {
            match run(&p.id,t.as_ref(),r).await {
                Ok(out) => return Ok(out),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    pub async fn translate_race(&self, r: &TranslateRequest) -> Response {
        if self.0.is_empty() {
            return Err(TranslateError::Unavailable("no profiles".into()));
        }
        let req = Arc::new(r.clone());
        let mut set = tokio::task::JoinSet::new();
        for (p, t) in &self.0 {
            let id = p.id.clone();
            let engine = t.clone();
            let req = req.clone();
            set.spawn(async move { run(&id, engine.as_ref(), &req).await });
        }
        let mut last = TranslateError::Unavailable("no profiles".into());
        while let Some(joined) = set.join_next().await {
            match joined {
                Ok(Ok(out)) => {
                    set.abort_all();
                    return Ok(out);
                }
                Ok(Err(e)) => last = e,
                Err(e) => last = e.into(),
            }
        }
        Err(last)
    }

    /// Results follow the requested ID order, including missing profiles.
    pub async fn translate_parallel(&self,r: &TranslateRequest,ids: &[String]) -> Vec<Response> {
        let r = Arc::new(r.clone());
        let mut tasks = Vec::new();
        for id in ids {
            let engine = self.0.iter().find(|(p,_)| &p.id == id).map(|(_,t)|t.clone());
            let id = id.clone();
            let request = r.clone();
            tasks.push(tokio::spawn(async move {
                match engine {
                    Some(t) => run(&id,t.as_ref(),&request).await,
                    None => Err(TranslateError::Unavailable(id)),
                }
            }));
        }
        let mut results = Vec::new();
        for task in tasks {
            results.push(task.await.unwrap_or_else(|e|Err(e.into())));
        }
        results
    }
}

#[cfg(test)]
mod tests;
