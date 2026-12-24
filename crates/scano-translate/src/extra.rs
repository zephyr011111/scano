use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha2::Sha256;
use time::{Month, OffsetDateTime, Weekday};

const CHROME_UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
const YANDEX_UA: &str =
    "ru.yandex.translate/21.15.4.21402814 (Xiaomi Redmi K20 Pro; Android 11)";

const BILIBILI_DEFAULT_BASE_URL: &str = "https://index-translate.bilibili.com/v1";
const BILIBILI_DEFAULT_MODEL: &str = "Index-Translate-35B-A3B";
const BILIBILI_SYSTEM_PROMPT: &str =
    "You are a professional translator. Output only the translation directly without any explanation or thinking process.";

const MS_SECRET_B64: &str =
    "oik6PdDdMnOXemTbwvMn9de/h9lFnfBaCWbGMMZqqoSaQaqUOqjVGm5NqsmjcBI1x+sS9ugjB55HEJWRiFXYFw==";
const VOLCENGINE_ENDPOINT: &str = "https://translate.volcengine.com/crx/translate/v1/";
const YOUDAO_WEB_ENDPOINT: &str = "https://dict.youdao.com/jsonapi_s?doctype=json&jsonversion=4";
const YOUDAO_WEB_KEY_FROM: &str = "webdict";
const YOUDAO_WEB_CLIENT: &str = "web";
const YOUDAO_WEB_SIGN_KEY: &str = "Mk6hqtUp33DGGtoS63tTJbMUYjRrG1Lu";
const YOUDAO_WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/120.0.0.0 Safari/537.36";
const YANDEX_ENDPOINT: &str = "https://translate.yandex.net/api/v1/tr.json/translate";

fn body_preview(body: &str) -> String {
    const MAX_CHARS: usize = 240;
    let trimmed = body.trim();
    let mut out: String = trimmed.chars().take(MAX_CHARS).collect();
    if trimmed.chars().count() > MAX_CHARS {
        out.push_str("...");
    }
    out
}

async fn read_json(provider: &str, resp: reqwest::Response) -> Result<Value, TranslateError> {
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(TranslateError::Message(format!(
            "{provider} HTTP {status}: {}",
            body_preview(&body)
        )));
    }
    serde_json::from_str(&body).map_err(|_| {
        TranslateError::Message(format!(
            "{provider} invalid JSON: {}",
            body_preview(&body)
        ))
    })
}

fn strip_think_blocks(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "<think>".len()..];
        if let Some(end) = after.find("</think>") {
            rest = &after[end + "</think>".len()..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out.trim().to_owned()
}

fn format_rfc1123(dt: OffsetDateTime) -> String {
    let wd = match dt.weekday() {
        Weekday::Monday => "Mon",
        Weekday::Tuesday => "Tue",
        Weekday::Wednesday => "Wed",
        Weekday::Thursday => "Thu",
        Weekday::Friday => "Fri",
        Weekday::Saturday => "Sat",
        Weekday::Sunday => "Sun",
    };
    let mon = match dt.month() {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sep",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    };
    format!(
        "{wd}, {:02} {mon} {:04} {:02}:{:02}:{:02} GMT",
        dt.day(),
        dt.year(),
        dt.hour(),
        dt.minute(),
        dt.second()
    )
}

fn non_empty_indices(texts: &[String]) -> Vec<usize> {
    texts
        .iter()
        .enumerate()
        .filter_map(|(i, s)| (!s.trim().is_empty()).then_some(i))
        .collect()
}

// ---------------------------------------------------------------------------
// 1. Bilibili Index-Translate (OpenAI-compatible free public API)
// ---------------------------------------------------------------------------

pub struct BilibiliFreeTranslator {
    http: Client,
    endpoint: String,
    model: String,
}

impl BilibiliFreeTranslator {
    pub fn new(endpoint: Option<&str>, model: Option<&str>) -> Result<Self, TranslateError> {
        let base_url = endpoint
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(BILIBILI_DEFAULT_BASE_URL);
        let model = model
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(BILIBILI_DEFAULT_MODEL)
            .to_owned();
        let http = crate::apply_proxy(
            Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent(CHROME_UA),
        )
        .build()?;
        Ok(Self {
            http,
            endpoint: format!("{}/chat/completions", base_url.trim_end_matches('/')),
            model,
        })
    }

    async fn translate_one(
        http: &Client,
        endpoint: &str,
        model: &str,
        from: &str,
        to: &str,
        text: &str,
    ) -> Result<String, TranslateError> {
        let prompt = format!("{BILIBILI_SYSTEM_PROMPT}\nTranslate from {from} to {to}.");
        let resp = http
            .post(endpoint)
            .bearer_auth("not-needed")
            .json(&json!({
                "model": model,
                "temperature": 0.1,
                "messages": [
                    { "role": "system", "content": prompt },
                    { "role": "user", "content": text }
                ]
            }))
            .send()
            .await?;
        let data = read_json("Bilibili", resp).await?;
        let raw = data
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                TranslateError::Message(format!(
                    "Bilibili invalid response: {}",
                    body_preview(&data.to_string())
                ))
            })?;
        let cleaned = strip_think_blocks(raw);
        if cleaned.is_empty() {
            return Err(TranslateError::Invalid("Bilibili"));
        }
        Ok(cleaned)
    }
}

#[async_trait]
impl Translator for BilibiliFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("bilibili", "哔哩哔哩翻译");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let (results, _) = translate_concurrent(&r.texts, |text| {
            let http = self.http.clone();
            let endpoint = self.endpoint.clone();
            let model = self.model.clone();
            let from = r.from.clone();
            let to = r.to.clone();
            async move {
                let translated =
                    Self::translate_one(&http, &endpoint, &model, &from, &to, &text).await?;
                Ok((translated, None))
            }
        })
        .await?;
        out.translations = results;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// 2. Microsoft Translator (Android App HMAC-SHA256, native batch)
// ---------------------------------------------------------------------------

pub fn sign_microsoft(endpoint_url: &str, date_rfc1123: &str, uuid_hex: &str) -> String {
    let key = STANDARD
        .decode(MS_SECRET_B64)
        .expect("static base64 key is valid");
    let stripped = endpoint_url
        .strip_prefix("https://")
        .unwrap_or(endpoint_url);
    let encoded_url = url_encode(stripped);
    let payload =
        format!("MSTranslatorAndroidApp{encoded_url}{date_rfc1123}{uuid_hex}").to_ascii_lowercase();
    let mut mac = Hmac::<Sha256>::new_from_slice(&key).expect("HMAC accepts any key length");
    mac.update(payload.as_bytes());
    let sig = STANDARD.encode(mac.finalize().into_bytes());
    format!("MSTranslatorAndroidApp::{sig}::{date_rfc1123}::{uuid_hex}")
}

fn ms_lang(code: &str) -> &str {
    match code {
        "zh-CHS" | "zh-CN" | "zh" => "zh-Hans",
        "zh-CHT" | "zh-TW" => "zh-Hant",
        other => other,
    }
}

fn parse_microsoft(v: &Value) -> Result<(Vec<String>, Option<String>), TranslateError> {
    let items = v
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or(TranslateError::Invalid("Microsoft"))?;
    let mut translations = Vec::with_capacity(items.len());
    let mut detected = None;
    for item in items {
        let text = item
            .pointer("/translations/0/text")
            .and_then(Value::as_str)
            .ok_or(TranslateError::Invalid("Microsoft"))?;
        translations.push(text.to_owned());
        if detected.is_none() {
            detected = item
                .pointer("/detectedLanguage/language")
                .and_then(Value::as_str)
                .map(String::from);
        }
    }
    Ok((translations, detected))
}

pub struct MicrosoftFreeTranslator(Client);

impl MicrosoftFreeTranslator {
    pub fn new() -> Result<Self, TranslateError> {
        Ok(Self(client().build()?))
    }
}

#[async_trait]
impl Translator for MicrosoftFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("microsoft", "微软翻译");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let active = non_empty_indices(&r.texts);
        if active.is_empty() {
            out.translations = r.texts.clone();
            return Ok(out);
        }
        let to = ms_lang(&r.to);
        let mut url = format!(
            "https://api.cognitive.microsofttranslator.com/translate?api-version=3.0&to={}",
            url_encode(to)
        );
        if !r.from.is_empty() && r.from != "auto" {
            url.push_str("&from=");
            url.push_str(&url_encode(ms_lang(&r.from)));
        }
        let date = format_rfc1123(OffsetDateTime::now_utc());
        let trace_id = uuid::Uuid::new_v4().to_string();
        let signature = sign_microsoft(&url, &date, &trace_id);
        let body: Vec<Value> = active
            .iter()
            .map(|&i| json!({ "Text": r.texts[i] }))
            .collect();
        let resp = self
            .0
            .post(&url)
            .header("User-Agent", "okhttp/4.5.0")
            .header("X-MT-Signature", signature)
            .header("X-ClientTraceId", trace_id)
            .json(&body)
            .header("Content-Type", "application/json; charset=UTF-8")
            .send()
            .await?;
        let data = read_json("Microsoft", resp).await?;
        let (translated, detected) = parse_microsoft(&data)?;
        if translated.len() != active.len() {
            return Err(TranslateError::Invalid("Microsoft"));
        }
        let mut results = r.texts.clone();
        for (idx, text) in active.into_iter().zip(translated) {
            results[idx] = text;
        }
        out.translations = results;
        out.detected_source_lang = detected;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------
// 3. Yandex Translate (Android API, concurrent per-paragraph)
// ---------------------------------------------------------------------------

fn yandex_lang(code: &str) -> &str {
    match code {
        "zh-CHS" | "zh-CN" | "zh-Hans" | "zh-CHT" | "zh-TW" | "zh-Hant" => "zh",
        other => other,
    }
}

fn yandex_lang_pair(from: &str, to: &str) -> String {
    let to = yandex_lang(to);
    if from.is_empty() || from == "auto" {
        to.to_owned()
    } else {
        format!("{}-{to}", yandex_lang(from))
    }
}

fn parse_yandex(v: &Value) -> Result<(String, Option<String>), TranslateError> {
    let text = v
        .pointer("/text/0")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(String::from)
        .ok_or(TranslateError::Invalid("Yandex"))?;
    let detected = v
        .get("lang")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.split_once('-').map_or(s, |(src, _)| src).to_owned());
    Ok((text, detected))
}

pub struct YandexFreeTranslator(Client);

impl YandexFreeTranslator {
    pub fn new() -> Result<Self, TranslateError> {
        Ok(Self(client().build()?))
    }
}

#[async_trait]
impl Translator for YandexFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("yandex", "Yandex 翻译");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let lang_pair = yandex_lang_pair(&r.from, &r.to);
        let (results, detected) = translate_concurrent(&r.texts, |text| {
            let http = self.0.clone();
            let lang_pair = lang_pair.clone();
            async move {
                let id = format!("{}-0-0", uuid::Uuid::new_v4().simple());
                let resp = http
                    .post(YANDEX_ENDPOINT)
                    .header("User-Agent", YANDEX_UA)
                    .query(&[
                        ("id", id.as_str()),
                        ("srv", "android"),
                        ("lang", lang_pair.as_str()),
                        ("format", "text"),
                    ])
                    .form(&[("text", text.as_str())])
                    .send()
                    .await?;
                let data = read_json("Yandex", resp).await?;
                parse_yandex(&data)
            }
        })
        .await?;
        out.translations = results;
        out.detected_source_lang = detected;
        Ok(out)
    }
}

// ── 6. Volcengine Free (火山翻译免 Key, manggo-plugin-free-pack) ─────────────

fn volcengine_lang(code: &str) -> &str {
    match code.trim() {
        "" | "auto" | "detect" => "detect",
        "zh-CHS" | "zh-CN" | "zh-Hans" | "zh" => "zh",
        "zh-CHT" | "zh-TW" | "zh-Hant" => "zh-Hant",
        other => other,
    }
}

fn parse_volcengine(v: &Value) -> Result<String, TranslateError> {
    if let Some(base) = v.get("base_resp").or_else(|| v.get("baseResp")).and_then(Value::as_object) {
        let code = base
            .get("status_code")
            .or_else(|| base.get("statusCode"))
            .and_then(|c| c.as_i64().map(|n| n.to_string()).or_else(|| c.as_str().map(String::from)))
            .unwrap_or_default();
        if !code.is_empty() && code != "0" {
            let msg = base
                .get("status_message")
                .or_else(|| base.get("statusMessage"))
                .and_then(Value::as_str)
                .unwrap_or("unknown error");
            return Err(TranslateError::Message(format!("火山翻译错误({code}): {msg}")));
        }
    }
    let text = v
        .get("translation")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or(TranslateError::Invalid("Volcengine"))?;
    Ok(text.to_owned())
}

pub struct VolcengineFreeTranslator(Client);

impl VolcengineFreeTranslator {
    pub fn new() -> Result<Self, TranslateError> {
        Ok(Self(client().build()?))
    }
}

#[async_trait]
impl Translator for VolcengineFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("volcengine", "火山翻译");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let from = volcengine_lang(&r.from);
        let to = volcengine_lang(&r.to);
        let (results, _) = translate_concurrent(&r.texts, |text| {
            let http = self.0.clone();
            let from = from.to_owned();
            let to = to.to_owned();
            async move {
                let resp = http
                    .post(VOLCENGINE_ENDPOINT)
                    .header("Accept", "application/json")
                    .header("Content-Type", "application/json")
                    .json(&json!({
                        "source_language": from,
                        "target_language": to,
                        "text": text,
                    }))
                    .send()
                    .await?;
                let data = read_json("Volcengine", resp).await?;
                Ok((parse_volcengine(&data)?, None))
            }
        })
        .await?;
        out.translations = results;
        Ok(out)
    }
}

// ── 5. Youdao Web Free (有道网页翻译免 Key, manggo-plugin-free-pack) ─────────

fn md5_hex(input: &str) -> String {
    scano_cloud_auth::hex_encode(Md5::digest(input.as_bytes()))
}

fn youdao_web_sign(text: &str) -> (String, usize) {
    let combined = format!("{text}{YOUDAO_WEB_KEY_FROM}");
    let time = combined.encode_utf16().count() % 10;
    let first = md5_hex(&combined);
    let sign = md5_hex(&format!(
        "{YOUDAO_WEB_CLIENT}{text}{time}{YOUDAO_WEB_SIGN_KEY}{first}"
    ));
    (sign, time)
}

fn youdao_lookup_lang(code: &str) -> &str {
    match code.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "" | "auto" => "auto",
        "zh" | "zh-cn" | "zh-tw" | "zh-chs" | "zh-cht" | "zh-hans" | "zh-hant" => "zh",
        "en" | "en-us" | "en-gb" => "en",
        "ja" | "ja-jp" => "ja",
        "ko" | "ko-kr" => "ko",
        "fr" | "fr-fr" => "fr",
        "de" | "de-de" => "de",
        "es" | "es-es" => "es",
        "ru" | "ru-ru" => "ru",
        "pt" | "pt-pt" | "pt-br" => "pt",
        _ => "",
    }
}

fn infer_youdao_lang(text: &str) -> &'static str {
    for ch in text.chars() {
        if ('\u{3040}'..='\u{30ff}').contains(&ch) {
            return "ja";
        }
        if ('\u{ac00}'..='\u{d7af}').contains(&ch) {
            return "ko";
        }
        if ('\u{4e00}'..='\u{9fff}').contains(&ch) {
            return "zh";
        }
        if ('\u{0400}'..='\u{04ff}').contains(&ch) {
            return "ru";
        }
    }
    if text.chars().any(|c| c.is_ascii_alphabetic()) {
        "en"
    } else {
        ""
    }
}

fn resolve_youdao_le(text: &str, from: &str, to: &str) -> &'static str {
    let src = youdao_lookup_lang(from);
    let dst = youdao_lookup_lang(to);
    let inferred = if src.is_empty() || src == "auto" {
        infer_youdao_lang(text)
    } else {
        match src {
            "zh" => "zh",
            "ja" => "ja",
            "ko" => "ko",
            "fr" => "fr",
            "de" => "de",
            "es" => "es",
            "ru" => "ru",
            "pt" => "pt",
            _ => "en",
        }
    };
    let target = if dst == "auto" { "" } else { dst };
    let pick = if inferred == "zh" && !target.is_empty() && target != "zh" {
        target
    } else if !inferred.is_empty() && inferred != "zh" && (target.is_empty() || target == "zh" || target == inferred) {
        inferred
    } else if !target.is_empty() && target != "zh" {
        target
    } else if !inferred.is_empty() && inferred != "auto" {
        inferred
    } else {
        "en"
    };
    match pick {
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        "pt" => "pt",
        _ => "en",
    }
}

fn collect_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => {
            let t = s.trim();
            if !t.is_empty() {
                out.push(t.to_owned());
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_strings(item, out);
            }
        }
        Value::Object(map) => {
            for key in ["#text", "value", "text", "translation", "tran"] {
                if let Some(Value::String(s)) = map.get(key) {
                    let t = s.trim();
                    if !t.is_empty() {
                        out.push(t.to_owned());
                        return;
                    }
                }
            }
        }
        _ => {}
    }
}

fn parse_youdao_web(v: &Value) -> Result<String, TranslateError> {
    if let Some(code) = v.get("errorCode").or_else(|| v.get("error_code")) {
        let code_str = code
            .as_i64()
            .map(|n| n.to_string())
            .or_else(|| code.as_str().map(String::from))
            .unwrap_or_default();
        if !code_str.is_empty() && code_str != "0" {
            return Err(TranslateError::Message(format!("有道翻译错误码: {code_str}")));
        }
    }
    if let Some(tran) = v.pointer("/fanyi/tran").and_then(Value::as_str) {
        let t = tran.trim();
        if !t.is_empty() {
            return Ok(t.to_owned());
        }
    }
    if let Some(trs) = v.pointer("/ec/word/trs").and_then(Value::as_array) {
        let mut lines = Vec::new();
        for entry in trs {
            let pos = entry.get("pos").and_then(Value::as_str).unwrap_or("").trim();
            let tran = entry.get("tran").and_then(Value::as_str).unwrap_or("").trim();
            if !tran.is_empty() {
                if pos.is_empty() {
                    lines.push(tran.to_owned());
                } else {
                    lines.push(format!("{pos} {tran}"));
                }
            }
        }
        if !lines.is_empty() {
            return Ok(lines.join("\n"));
        }
    }
    let mut parts = Vec::new();
    if let Some(ce) = v.pointer("/ce/word/trs") {
        collect_strings(ce, &mut parts);
    }
    if parts.is_empty() {
        if let Some(wt) = v.pointer("/web_trans/web-translation").and_then(Value::as_array) {
            for item in wt.iter().take(3) {
                if let Some(t) = item.get("trans") {
                    collect_strings(t, &mut parts);
                }
            }
        }
    }
    if parts.is_empty() {
        return Err(TranslateError::Invalid("YoudaoWeb"));
    }
    Ok(parts.join("\n"))
}

pub struct YoudaoWebFreeTranslator(Client);

impl YoudaoWebFreeTranslator {
    pub fn new() -> Result<Self, TranslateError> {
        Ok(Self(client().build()?))
    }
}

#[async_trait]
impl Translator for YoudaoWebFreeTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("youdao_web", "有道翻译");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let (results, _) = translate_concurrent(&r.texts, |text| {
            let http = self.0.clone();
            let from = r.from.clone();
            let to = r.to.clone();
            async move {
                let le = resolve_youdao_le(&text, &from, &to);
                let (sign, time) = youdao_web_sign(&text);
                let t_str = time.to_string();
                let resp = http
                    .get(YOUDAO_WEB_ENDPOINT)
                    .query(&[
                        ("q", text.as_str()),
                        ("keyfrom", YOUDAO_WEB_KEY_FROM),
                        ("sign", sign.as_str()),
                        ("client", YOUDAO_WEB_CLIENT),
                        ("t", t_str.as_str()),
                        ("le", le),
                    ])
                    .header("Accept", "application/json, text/plain, */*")
                    .header("Origin", "https://www.youdao.com")
                    .header("Referer", "https://www.youdao.com/")
                    .header("User-Agent", YOUDAO_WEB_UA)
                    .send()
                    .await?;
                let data = read_json("YoudaoWeb", resp).await?;
                Ok((parse_youdao_web(&data)?, None))
            }
        })
        .await?;
        out.translations = results;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scano_core::config::TranslateProviderKind as Kind;

    #[test]
    fn microsoft_signature_is_deterministic() {
        let url = "https://api.cognitive.microsofttranslator.com/translate?api-version=3.0&to=zh-Hans";
        let date = "Thu, 01 Jan 1970 00:00:00 GMT";
        let uuid = "0123456789abcdef0123456789abcdef";
        let sig1 = sign_microsoft(url, date, uuid);
        let sig2 = sign_microsoft(url, date, uuid);
        assert_eq!(sig1, sig2);
        let parts: Vec<&str> = sig1.split("::").collect();
        assert_eq!(parts.len(), 4);
        assert_eq!(parts[0], "MSTranslatorAndroidApp");
        assert_eq!(parts[2], date);
        assert_eq!(parts[3], uuid);
        assert_eq!(STANDARD.decode(parts[1]).unwrap().len(), 32);
    }

    #[test]
    fn parse_microsoft_response() {
        let v = json!([
            {"detectedLanguage": {"language": "en", "score": 1.0}, "translations": [{"text": "你好", "to": "zh-Hans"}]},
            {"detectedLanguage": {"language": "en", "score": 1.0}, "translations": [{"text": "世界", "to": "zh-Hans"}]}
        ]);
        let (texts, lang) = parse_microsoft(&v).unwrap();
        assert_eq!(texts, vec!["你好", "世界"]);
        assert_eq!(lang.as_deref(), Some("en"));
        assert!(parse_microsoft(&json!([])).is_err());
        assert!(parse_microsoft(&json!({})).is_err());
    }

    #[test]
    fn strip_think_blocks_removes_reasoning() {
        assert_eq!(strip_think_blocks("你好"), "你好");
        assert_eq!(
            strip_think_blocks("<think>let me think...</think>\n你好世界"),
            "你好世界"
        );
        assert_eq!(
            strip_think_blocks("<think>a</think>Hello<think>b</think> world "),
            "Hello world"
        );
        assert_eq!(strip_think_blocks("Hello<think>unclosed"), "Hello");
    }

    #[test]
    fn parse_yandex_response() {
        let v = json!({"code": 200, "lang": "en-zh", "text": ["你好"]});
        let (text, lang) = parse_yandex(&v).unwrap();
        assert_eq!(text, "你好");
        assert_eq!(lang.as_deref(), Some("en"));
        assert_eq!(yandex_lang_pair("auto", "zh-CHS"), "zh");
        assert_eq!(yandex_lang_pair("en", "zh-CN"), "en-zh");
        assert!(parse_yandex(&json!({"code": 200, "text": []})).is_err());
    }

    #[test]
    fn parse_volcengine_and_youdao_web() {
        assert_eq!(
            parse_volcengine(&json!({"translation": "你好世界"})).unwrap(),
            "你好世界"
        );
        assert!(parse_volcengine(&json!({"base_resp": {"status_code": 1, "status_message": "err"}})).is_err());

        let (sign, time) = youdao_web_sign("hello");
        assert_eq!(sign.len(), 32);
        assert_eq!(time, ("hellowebdict".len()) % 10);
        assert_eq!(
            parse_youdao_web(&json!({"fanyi": {"tran": "你好"}})).unwrap(),
            "你好"
        );
        assert_eq!(
            parse_youdao_web(&json!({"ec": {"word": {"trs": [{"pos": "n.", "tran": "苹果"}]}}})).unwrap(),
            "n. 苹果"
        );
    }

    #[test]
    fn build_active_free_translators_and_reject_retired() {
        for kind in [
            Kind::BilibiliFree,
            Kind::MicrosoftFree,
            Kind::YandexFree,
            Kind::VolcengineFree,
            Kind::YoudaoWebFree,
        ] {
            let profile = TranslateProfile::new("test", kind);
            assert!(
                build_translator(&profile, None).is_some(),
                "expected {kind:?} to build without API key"
            );
        }
        for retired in [Kind::TransmartFree, Kind::IcibaFree, Kind::LocalLlama, Kind::LocalNmt] {
            let profile = TranslateProfile::new("retired", retired);
            assert!(build_translator(&profile, None).is_none());
        }
    }
}
