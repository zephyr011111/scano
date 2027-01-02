use super::*;
use futures_util::stream::{self, StreamExt};
use std::time::Instant;
use tokio::sync::Mutex;

const HOME: &str = "https://cn.bing.com/translator";
const EDGE_ENDPOINT: &str = "https://edge.microsoft.com/translate/translatetext";
const TTS_ENDPOINT: &str = "https://cn.bing.com/tfettts";
const EDGE_MAJOR: &str = "151";
const EDGE_VERSION: &str = "151.0.4129.59";
const EDGE_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/151.0.0.0 Safari/537.36 Edg/151.0.0.0";
const INVALID: TranslateError = TranslateError::Invalid("Bing");

pub struct BingFreeTranslator {
    http: Client,
    session: Mutex<Option<Session>>,
}

struct Session {
    ig: String,
    iid: String,
    key: String,
    token: String,
    started: Instant,
    ttl: Duration,
    counter: u64,
}

fn extract_params_array(html: &str) -> Result<&str, TranslateError> {
    let rest = html
        .split_once("params_AbusePreventionHelper")
        .ok_or(INVALID)?
        .1
        .trim_start();
    let rest = rest.strip_prefix('=').ok_or(INVALID)?.trim_start();
    if !rest.starts_with('[') {
        return Err(INVALID);
    }
    let end = rest.find(']').ok_or(INVALID)?;
    Ok(&rest[..=end])
}

fn extract_ig(html: &str) -> Result<String, TranslateError> {
    let mut search = html;
    while let Some((_, after)) = search.split_once("IG") {
        let trimmed = after.trim_start();
        if let Some(after_colon) = trimmed.strip_prefix(':') {
            let after_quote = after_colon.trim_start().strip_prefix('"');
            if let Some(rest) = after_quote
                && let Some(end) = rest.find('"')
            {
                let val = &rest[..end];
                if !val.is_empty() && val.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Ok(val.to_owned());
                }
            }
        }
        search = after;
    }
    Err(INVALID)
}

fn extract_iid(html: &str) -> Result<String, TranslateError> {
    let mut search = html;
    while let Some((_, after)) = search.split_once("data-iid=\"translator.") {
        if let Some(end) = after.find('"') {
            let digits = &after[..end];
            if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
                return Ok(format!("translator.{digits}"));
            }
        }
        search = after;
    }
    Err(INVALID)
}

fn session(html: &str) -> Result<Session, TranslateError> {
    let params = extract_params_array(html)?;
    let (key, token, ttl): (u64, String, u64) = serde_json::from_str(params).map_err(|_| INVALID)?;
    Ok(Session {
        ig: extract_ig(html)?,
        iid: extract_iid(html)?,
        key: key.to_string(),
        token,
        started: Instant::now(),
        ttl: Duration::from_millis(ttl),
        counter: 0,
    })
}

pub(super) fn lang(code: &str) -> &str {
    match code {
        "auto" => "auto-detect",
        "zh-CHS" | "zh-CN" => "zh-Hans",
        "zh-CHT" | "zh-TW" => "zh-Hant",
        other => other,
    }
}

pub(super) fn parse(v: &Value) -> Result<(String,Option<String>),TranslateError> {
    let text = v.pointer("/0/translations/0/text").and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty()).ok_or(INVALID)?;
    Ok((text.into(), v.pointer("/0/detectedLanguage/language")
        .and_then(Value::as_str).map(String::from)))
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\n' && c != '\t' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn split_tts_chunks(text: &str, max_chars: usize) -> Vec<&str> {
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let mut count = 0usize;
    let mut last_break: Option<(usize, usize)> = None;
    for (idx, ch) in text.char_indices() {
        count += 1;
        let next = idx + ch.len_utf8();
        if matches!(ch, '。' | '！' | '？' | '.' | '!' | '?' | '\n' | ';' | '；') {
            last_break = Some((next, count));
        }
        if count >= max_chars {
            let cut = last_break
                .filter(|&(_, c)| c >= max_chars / 3)
                .map_or(next, |(b, _)| b);
            let piece = text[start..cut].trim();
            if !piece.is_empty() {
                chunks.push(piece);
            }
            start = cut;
            count = text[start..next].chars().count();
            last_break = None;
        }
    }
    let tail = text[start..].trim();
    if !tail.is_empty() {
        chunks.push(tail);
    }
    chunks
}

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

/// Splits text into chunks of roughly `max_chars` Unicode scalars, preferring
/// paragraph breaks, sentence punctuation, then whitespace so words and
/// multi-codepoint clusters are not split mid-token when a boundary exists.
fn split_bing_chunks(text: &str, max_chars: usize) -> Vec<&str> {
    if max_chars == 0 || text.is_empty() {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let mut start = 0usize;
    let mut count = 0usize;
    let mut last_para: Option<usize> = None;
    let mut last_sent: Option<usize> = None;
    let mut last_space: Option<usize> = None;
    let min_break_count = max_chars / 2;

    let mut iter = text.char_indices().peekable();
    while let Some((idx, ch)) = iter.next() {
        count += 1;
        let next = idx + ch.len_utf8();
        if count >= min_break_count {
            if ch == '\n' {
                last_para = Some(next);
            } else if matches!(ch, '。' | '！' | '？' | '.' | '!' | '?' | ';' | '；') {
                last_sent = Some(next);
            } else if ch.is_whitespace() {
                last_space = Some(next);
            }
        }
        if count >= max_chars {
            let cut = last_para
                .or(last_sent)
                .or(last_space)
                .unwrap_or_else(|| {
                    // Fallback hard cut: keep trailing combining marks / ZWJ emoji together.
                    let mut end = next;
                    let mut prev_was_zwj = ch == '\u{200d}';
                    while let Some(&(pidx, pch)) = iter.peek() {
                        let is_ext = prev_was_zwj
                            || matches!(
                                pch,
                                '\u{0300}'..='\u{036f}'
                                    | '\u{064b}'..='\u{065f}'
                                    | '\u{0670}'
                                    | '\u{200d}'
                                    | '\u{fe0e}'
                                    | '\u{fe0f}'
                                    | '\u{1f3fb}'..='\u{1f3ff}'
                            );
                        if !is_ext {
                            break;
                        }
                        prev_was_zwj = pch == '\u{200d}';
                        end = pidx + pch.len_utf8();
                        iter.next();
                    }
                    end
                });
            chunks.push(&text[start..cut]);
            start = cut;
            count = match iter.peek() {
                Some(&(next_idx, _)) if cut < next_idx => text[start..next_idx].chars().count(),
                _ => 0,
            };
            last_para = None;
            last_sent = None;
            last_space = None;
        }
    }
    if start < text.len() {
        chunks.push(&text[start..]);
    }
    chunks
}

impl BingFreeTranslator {
    pub fn new() -> Result<Self,TranslateError> {
        Ok(Self {
            http: crate::apply_proxy(
                Client::builder()
                    .timeout(Duration::from_secs(8))
                    .user_agent(UA)
                    .cookie_store(true),
            )
            .build()?,
            session: Mutex::new(None),
        })
    }

    pub async fn warmup(&self) {
        let _ = self.ticket().await;
    }

    /// Synthesize speech into MP3 bytes using Microsoft Bing Translator's free
    /// Azure Neural voice endpoint (`cn.bing.com/tfettts`), reusing the cached session.
    pub async fn synthesize(&self, text: &str, lang_code: &str) -> Result<Vec<u8>, TranslateError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let (xml_lang, voice) = match lang_code.trim().to_ascii_lowercase().as_str() {
            s if s.starts_with("zh-tw") || s.starts_with("zh-hk") || s.starts_with("zh-cht") => {
                ("zh-TW", "zh-TW-HsiaoChenNeural")
            }
            s if s.starts_with("zh") => ("zh-CN", "zh-CN-XiaoxiaoNeural"),
            s if s.starts_with("ja") => ("ja-JP", "ja-JP-NanamiNeural"),
            s if s.starts_with("ko") => ("ko-KR", "ko-KR-SunHiNeural"),
            s if s.starts_with("fr") => ("fr-FR", "fr-FR-DeniseNeural"),
            s if s.starts_with("de") => ("de-DE", "de-DE-KatjaNeural"),
            s if s.starts_with("es") => ("es-ES", "es-ES-ElviraNeural"),
            _ => ("en-US", "en-US-JennyNeural"),
        };

        let mut all_mp3 = Vec::new();
        for chunk in split_tts_chunks(trimmed, 420) {
            let escaped = xml_escape(chunk);
            let ssml = format!(
                "<speak version='1.0' xml:lang='{xml_lang}'><voice xml:lang='{xml_lang}' name='{voice}'><prosody rate='0%'>{escaped}</prosody></voice></speak>"
            );
            let mut got = None;
            for _ in 0..2 {
                let (ig, iid, key, token) = self.ticket().await?;
                let reply = self
                    .http
                    .post(TTS_ENDPOINT)
                    .header("Referer", HOME)
                    .query(&[
                        ("isVertical", "1"),
                        ("IG", ig.as_str()),
                        ("IID", iid.as_str()),
                    ])
                    .form(&[
                        ("ssml", ssml.as_str()),
                        ("token", token.as_str()),
                        ("key", key.as_str()),
                    ])
                    .send()
                    .await?;
                if reply.status().is_success() {
                    let bytes = reply.bytes().await?;
                    if bytes.len() > 256 {
                        got = Some(bytes);
                        break;
                    }
                }
                *self.session.lock().await = None;
            }
            let bytes = got.ok_or(INVALID)?;
            all_mp3.extend_from_slice(&bytes);
        }
        Ok(all_mp3)
    }

    async fn ticket(&self) -> Result<(String, String, String, String), TranslateError> {
        let mut cache = self.session.lock().await;
        if cache.as_ref().is_none_or(|s| s.started.elapsed() >= s.ttl) {
            let html = self.http.get(HOME).send().await?.error_for_status()?.text().await?;
            *cache = Some(session(&html)?);
        }
        let s = cache.as_mut().ok_or(INVALID)?;
        s.counter += 1;
        Ok((s.ig.clone(), format!("{}.{}", s.iid, s.counter), s.key.clone(), s.token.clone()))
    }

    async fn fetch(&self, r: &TranslateRequest, text: &str)
        -> Result<(String, Option<String>), TranslateError>
    {
        let mut query: Vec<(&str, &str)> = Vec::with_capacity(3);
        let from_norm = r.from.trim();
        if !from_norm.is_empty() && from_norm != "auto" {
            query.push(("from", lang(from_norm)));
        }
        let to_code = lang(r.to.trim());
        query.push(("to", to_code));
        query.push(("isEnterpriseClient", "false"));

        let reply = self
            .http
            .post(EDGE_ENDPOINT)
            .query(&query)
            .header("Accept", "*/*")
            .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8,en-GB;q=0.7,en-US;q=0.6")
            .header("Content-Type", "application/json")
            .header(
                "Sec-CH-UA",
                format!(r#""Not=A?Brand";v="99", "Microsoft Edge";v="{EDGE_MAJOR}", "Chromium";v="{EDGE_MAJOR}""#),
            )
            .header("Sec-CH-UA-Mobile", "?0")
            .header("Sec-CH-UA-Platform", r#""Windows""#)
            .header("Sec-Mesh-Client-Arch", "x86_64")
            .header("Sec-Mesh-Client-Edge-Channel", "stable")
            .header("Sec-Mesh-Client-Edge-Version", EDGE_VERSION)
            .header("Sec-Mesh-Client-OS", "Windows")
            .header("Sec-Mesh-Client-OS-Version", "10.0.26200")
            .header("Sec-Mesh-Client-WebView", "0")
            .header("User-Agent", EDGE_UA)
            .header("X-Edge-Shopping-Flag", "0")
            .json(&[text])
            .send()
            .await?;
        let status = reply.status();
        let body = reply.text().await?;
        if !status.is_success() {
            let preview: String = body.trim().chars().take(180).collect();
            return Err(TranslateError::Message(format!(
                "Bing HTTP {}{}",
                status.as_u16(),
                if preview.is_empty() { String::new() } else { format!(": {preview}") }
            )));
        }
        let data: Value = serde_json::from_str(&body).map_err(|_| INVALID)?;
        if let Some(err) = data.get("error").and_then(Value::as_object) {
            let msg = err.get("message").and_then(Value::as_str).unwrap_or("unknown error");
            return Err(TranslateError::Message(format!("Bing: {msg}")));
        }
        parse(&data)
    }

    async fn translate_one(&self, r: &TranslateRequest, text: &str)
        -> Result<(String, Option<String>), TranslateError> {
        let mut result = String::new();
        let mut detected = None;
        for part in split_bing_chunks(text, 4000) {
            if part.trim().is_empty() {
                result.push_str(part);
                continue;
            }
            let (translated, lang) = self.fetch(r, part).await?;
            result.push_str(&translated);
            detected = detected.or(lang);
        }
        Ok((result, detected))
    }
}

#[async_trait]
impl Translator for BingFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("bing", "Bing");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let mut results = r.texts.clone();
        let mut detected_by_idx: Vec<Option<String>> = vec![None; r.texts.len()];
        let futs: Vec<_> = r
            .texts
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.trim().is_empty())
            .map(|(i, s)| async move {
                let (t, l) = self.translate_one(r, s).await?;
                Ok::<_, TranslateError>((i, t, l))
            })
            .collect();
        let mut pending = stream::iter(futs).buffer_unordered(5);
        while let Some(item) = pending.next().await {
            let (i, t, l) = item?;
            results[i] = t;
            detected_by_idx[i] = l;
        }
        out.detected_source_lang = detected_by_idx.into_iter().flatten().next();
        out.translations = results;
        Ok(out)
    }
}

#[test]
fn session_fields() {
    let s = session(r#"IG:"ABC" data-iid="translator.5024" params_AbusePreventionHelper = [123,"test",3600000]"#).unwrap();
    assert_eq!(s.ttl,Duration::from_secs(3600));
    assert_eq!(s.key,"123");
    assert_eq!(s.ig, "ABC");
    assert_eq!(s.iid, "translator.5024");
    assert_eq!(s.token, "test");

    let s2 = session(r#"var x={IG : "XYZ987"}; <div data-iid="translator.5028"></div> var params_AbusePreventionHelper=[9999,"tok-1",120000];"#).unwrap();
    assert_eq!(s2.ig, "XYZ987");
    assert_eq!(s2.iid, "translator.5028");
    assert_eq!(s2.key, "9999");
    assert_eq!(s2.token, "tok-1");
    assert_eq!(s2.ttl, Duration::from_secs(120));

    assert!(session(r#"IG:"ABC" data-iid="translator.5024""#).is_err());
    assert!(session(r#"params_AbusePreventionHelper=[1,"t",10] IG:"!bad""#).is_err());
}

#[test]
fn bing_chunk_boundaries() {
    let text = format!("{} {} {}", "alpha".repeat(12), "beta gamma.", "delta".repeat(10));
    let chunks = split_bing_chunks(&text, 80);
    assert_eq!(chunks.concat(), text);
    assert!(chunks.len() >= 2);
    assert!(chunks[0].ends_with("beta gamma.") || chunks[0].ends_with(' '));

    // Combining accent & emoji at hard boundary must stay intact.
    let no_space = format!("{}e\u{0301}x", "a".repeat(9));
    let c2 = split_bing_chunks(&no_space, 10);
    assert_eq!(c2.concat(), no_space);
    assert!(c2[0].ends_with("e\u{0301}"));
}
