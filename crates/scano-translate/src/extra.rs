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
        let from_name = llm_lang_name(from);
        let to_name = llm_lang_name(to);
        let prompt = format!("{BILIBILI_SYSTEM_PROMPT}\nTranslate from {from_name} to {to_name}.");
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
        if data.pointer("/choices/0/finish_reason").and_then(Value::as_str) == Some("length") {
            return Err(TranslateError::Message(
                "Bilibili 响应被截断（finish_reason=length）".into(),
            ));
        }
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

fn is_traditional_or_yue(code: &str) -> bool {
    matches!(
        code.trim().to_ascii_lowercase().replace('_', "-").as_str(),
        "zh-cht" | "zh-tw" | "zh-hant" | "zh-hk" | "yue"
    )
}

fn is_hk_or_yue(code: &str) -> bool {
    matches!(
        code.trim().to_ascii_lowercase().replace('_', "-").as_str(),
        "zh-hk" | "yue"
    )
}

fn yandex_lang(code: &str) -> &str {
    match code.trim() {
        "zh-CHS" | "zh-CN" | "zh-Hans" | "zh" => "zh",
        "zh-CHT" | "zh-TW" | "zh-Hant" => "zh",
        other => other,
    }
}

/// Validates that Yandex supports the requested direction.
/// Yandex Android API only outputs Simplified Chinese (`zh`); it silently downgrades
/// Traditional Chinese targets to Simplified and rejects `zh-HK`/`yue` with HTTP 400 (501).
fn yandex_lang_pair_checked(from: &str, to: &str) -> Result<String, TranslateError> {
    if is_traditional_or_yue(to) {
        return Err(TranslateError::Unavailable(format!(
            "Yandex 翻译不支持目标语种 {to}（仅支持简体中文）"
        )));
    }
    let from_trimmed = from.trim();
    if is_hk_or_yue(from_trimmed) {
        return Err(TranslateError::Unavailable(format!(
            "Yandex 翻译不支持源语种 {from_trimmed}"
        )));
    }
    let to = yandex_lang(to);
    if from_trimmed.is_empty() || from_trimmed.eq_ignore_ascii_case("auto") {
        Ok(to.to_owned())
    } else {
        Ok(format!("{}-{to}", yandex_lang(from_trimmed)))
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
        let lang_pair = yandex_lang_pair_checked(&r.from, &r.to)?;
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

fn parse_volcengine(v: &Value) -> Result<(String, Option<String>), TranslateError> {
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
    let detected = v
        .get("detected_language")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    Ok((text.to_owned(), detected))
}

fn volcengine_check_target(to: &str) -> Result<(), TranslateError> {
    if is_hk_or_yue(to) {
        return Err(TranslateError::Unavailable(format!(
            "火山翻译暂不支持目标语种 {to}（会原样回吐原文）"
        )));
    }
    Ok(())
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
        volcengine_check_target(&r.to)?;
        let from = volcengine_lang(&r.from);
        let to = volcengine_lang(&r.to);
        let (results, detected) = translate_concurrent(&r.texts, |text| {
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
                let (translated, lang) = parse_volcengine(&data)?;
                // Guard against silent echo when API reports a different source language.
                if is_hk_or_yue(&to)
                    && translated.trim() == text.trim()
                    && lang.as_deref().is_some_and(|l| !l.eq_ignore_ascii_case(&to))
                {
                    return Err(TranslateError::Unavailable(format!(
                        "火山翻译未翻译目标语种 {to}"
                    )));
                }
                Ok((translated, lang))
            }
        })
        .await?;
        out.translations = results;
        out.detected_source_lang = detected;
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

fn is_youdao_foreign(code: &str) -> bool {
    matches!(code, "en" | "ja" | "ko" | "fr" | "de" | "es" | "ru" | "pt")
}

fn youdao_lookup_lang(code: &str) -> &str {
    match code.trim().to_ascii_lowercase().replace('_', "-").as_str() {
        "" | "auto" => "auto",
        "zh" | "zh-cn" | "zh-chs" | "zh-hans" => "zh",
        "zh-tw" | "zh-cht" | "zh-hant" => "zh-CHT",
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

/// Scans the full text so Japanese sentences starting with Kanji (e.g. "今日は...")
/// are detected as `ja` rather than short-circuiting to `zh` on the first Han char.
/// Returns `""` when the script is ambiguous (e.g. Latin text with diacritics that
/// cannot be safely assumed to be English).
fn infer_youdao_lang(text: &str) -> &'static str {
    let mut has_kana = false;
    let mut has_hangul = false;
    let mut has_han = false;
    let mut has_cyrillic = false;
    let mut has_ukrainian_marker = false;
    let mut has_arabic = false;
    let mut has_thai = false;
    let mut has_devanagari = false;
    let mut has_non_ascii_latin = false;
    let mut has_ascii_alpha = false;
    let mut has_de_marker = false;
    let mut has_fr_marker = false;
    let mut has_es_marker = false;
    let mut has_pt_marker = false;
    let mut has_tr_marker = false;
    let mut has_pl_marker = false;

    for ch in text.chars() {
        match ch {
            '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff65}'..='\u{ff9f}' => {
                has_kana = true;
            }
            '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' => {
                has_hangul = true;
            }
            '\u{4e00}'..='\u{9fff}' | '\u{3400}'..='\u{4dbf}' => {
                has_han = true;
            }
            '\u{0400}'..='\u{04ff}' => {
                has_cyrillic = true;
                if matches!(ch, 'і' | 'ї' | 'є' | 'ґ' | 'І' | 'Ї' | 'Є' | 'Ґ') {
                    has_ukrainian_marker = true;
                }
            }
            '\u{0600}'..='\u{06ff}' | '\u{0750}'..='\u{077f}' | '\u{08a0}'..='\u{08ff}' => {
                has_arabic = true;
            }
            '\u{0e00}'..='\u{0e7f}' => {
                has_thai = true;
            }
            '\u{0900}'..='\u{097f}' => {
                has_devanagari = true;
            }
            'ß' | 'ẞ' => {
                has_non_ascii_latin = true;
                has_de_marker = true;
            }
            'œ' | 'Œ' => {
                has_non_ascii_latin = true;
                has_fr_marker = true;
            }
            '¿' | '¡' | 'ñ' | 'Ñ' => {
                has_non_ascii_latin = true;
                has_es_marker = true;
            }
            'ã' | 'Ã' | 'õ' | 'Õ' => {
                has_non_ascii_latin = true;
                has_pt_marker = true;
            }
            'ğ' | 'Ğ' | 'ş' | 'Ş' | 'ı' | 'İ' => {
                has_non_ascii_latin = true;
                has_tr_marker = true;
            }
            'ł' | 'Ł' | 'ą' | 'Ą' | 'ę' | 'Ę' | 'ż' | 'Ż' | 'ź' | 'Ź' => {
                has_non_ascii_latin = true;
                has_pl_marker = true;
            }
            '\u{00c0}'..='\u{024f}' => {
                has_non_ascii_latin = true;
            }
            c if c.is_ascii_alphabetic() => {
                has_ascii_alpha = true;
            }
            _ => {}
        }
    }

    if has_arabic {
        "ar"
    } else if has_thai {
        "th"
    } else if has_devanagari {
        "hi"
    } else if has_kana {
        "ja"
    } else if has_hangul {
        "ko"
    } else if has_cyrillic {
        if has_ukrainian_marker { "uk" } else { "ru" }
    } else if has_han {
        "zh"
    } else if has_tr_marker {
        "tr"
    } else if has_pl_marker {
        "pl"
    } else if has_de_marker {
        "de"
    } else if has_fr_marker {
        "fr"
    } else if has_es_marker {
        "es"
    } else if has_pt_marker {
        "pt"
    } else if has_non_ascii_latin {
        // Ambiguous accented Latin (could be fr/de/es/pt/nl/it/vi): do not fabricate "en".
        ""
    } else if has_ascii_alpha {
        if looks_like_non_english_ascii(text) {
            ""
        } else {
            "en"
        }
    } else {
        ""
    }
}

/// Detects common unaccented ASCII German/French/Spanish/Portuguese/Dutch/Italian
/// sentences via high-frequency stopwords so `YoudaoWebFree` never sends them with `le=en`.
fn looks_like_non_english_ascii(text: &str) -> bool {
    const EN_STOPS: &[&str] = &[
        "the", "and", "is", "are", "was", "were", "have", "has", "with", "this", "that", "for",
        "not", "you", "they", "from", "will", "would", "can", "could", "should", "what", "which",
    ];
    const DE_STOPS: &[&str] = &[
        "der", "die", "das", "und", "ist", "ein", "eine", "einen", "einem", "einer", "nicht",
        "ich", "sie", "wir", "ihr", "mit", "auf", "auch", "wie", "wird", "sind", "aber", "oder",
        "heute", "guten", "tag", "haben", "war", "nach", "bei", "aus", "zum", "zur", "dem", "den",
    ];
    const FR_STOPS: &[&str] = &[
        "le", "la", "les", "des", "une", "est", "dans", "pour", "avec", "que", "qui", "nous",
        "vous", "sont", "pas", "mais", "sur", "plus", "bonjour", "merci", "tout", "comme", "cest",
        "aux", "ces", "par", "ses",
    ];
    const ES_PT_IT_NL_STOPS: &[&str] = &[
        "el", "los", "las", "una", "por", "para", "con", "del", "como", "pero", "hola", "buenos",
        "dias", "esta", "muy", "gracias", "uma", "nao", "com", "voce", "obrigado", "sono", "della",
        "degli", "che", "gli", "ciao", "grazie", "het", "een", "van", "niet", "voor", "zijn",
    ];

    let mut en_hits = 0usize;
    let mut de_hits = 0usize;
    let mut fr_hits = 0usize;
    let mut other_hits = 0usize;
    for raw in text.split(|c: char| !c.is_ascii_alphabetic()) {
        if raw.len() < 2 {
            continue;
        }
        let w = raw.to_ascii_lowercase();
        if EN_STOPS.contains(&w.as_str()) {
            en_hits += 1;
        }
        if DE_STOPS.contains(&w.as_str()) {
            de_hits += 1;
        }
        if FR_STOPS.contains(&w.as_str()) {
            fr_hits += 1;
        }
        if ES_PT_IT_NL_STOPS.contains(&w.as_str()) {
            other_hits += 1;
        }
    }
    let best_foreign = de_hits.max(fr_hits).max(other_hits);
    best_foreign >= 2 && best_foreign > en_hits
}

/// Validates that `YoudaoWebFree` supports the requested direction and returns
/// `(le, expected_fanyi_direction)` where `expected_fanyi_direction` is `(src, dst)`
/// using normalized codes (`"zh"` for Simplified Chinese).
/// `dict.youdao.com/jsonapi_s` only translates `zh-CHS <-> {en,ja,ko,fr,de,es,ru,pt}`.
fn resolve_youdao_direction(
    text: &str,
    from: &str,
    to: &str,
) -> Result<(&'static str, (&'static str, &'static str)), TranslateError> {
    let dst_raw = youdao_lookup_lang(to);
    if dst_raw == "zh-CHT" || is_hk_or_yue(to) {
        return Err(TranslateError::Unavailable(format!(
            "有道网页翻译不支持目标语种 {to}（仅支持简体中文）"
        )));
    }
    let dst = match dst_raw {
        "zh" => "zh",
        "en" => "en",
        "ja" => "ja",
        "ko" => "ko",
        "fr" => "fr",
        "de" => "de",
        "es" => "es",
        "ru" => "ru",
        "pt" => "pt",
        _ => {
            return Err(TranslateError::Unavailable(format!(
                "有道网页翻译不支持目标语种 {to}"
            )));
        }
    };

    let src_raw = youdao_lookup_lang(from);
    let src: &'static str = if from.trim().is_empty() || src_raw == "auto" {
        let inferred = infer_youdao_lang(text);
        match inferred {
            "zh" => "zh",
            "en" => "en",
            "ja" => "ja",
            "ko" => "ko",
            "fr" => "fr",
            "de" => "de",
            "es" => "es",
            "ru" => "ru",
            "pt" => "pt",
            "" => {
                return Err(TranslateError::Unavailable(
                    "有道网页翻译无法可靠识别该文本源语种".into(),
                ));
            }
            other => {
                return Err(TranslateError::Unavailable(format!(
                    "有道网页翻译不支持源语种 {other}"
                )));
            }
        }
    } else {
        match src_raw {
            "zh" | "zh-CHT" => "zh",
            "en" => "en",
            "ja" => "ja",
            "ko" => "ko",
            "fr" => "fr",
            "de" => "de",
            "es" => "es",
            "ru" => "ru",
            "pt" => "pt",
            _ => {
                return Err(TranslateError::Unavailable(format!(
                    "有道网页翻译不支持源语种 {from}"
                )));
            }
        }
    };

    if src == "zh" && is_youdao_foreign(dst) {
        Ok((dst, ("zh", dst)))
    } else if dst == "zh" && is_youdao_foreign(src) {
        Ok((src, (src, "zh")))
    } else {
        Err(TranslateError::Unavailable(format!(
            "有道网页翻译仅支持简中与英/日/韩/法/德/西/俄/葡互译，不支持 {src}->{dst}"
        )))
    }
}

fn contains_youdao_tag(s: &str) -> bool {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i + 4 < bytes.len() {
        if bytes[i] == b'<' && matches!(bytes[i + 1], b's' | b'e') && bytes[i + 2] == b':' {
            let mut j = i + 3;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i + 3 && j < bytes.len() && bytes[j] == b'>' {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn is_garbled_youdao(s: &str) -> bool {
    if contains_youdao_tag(s) {
        return true;
    }
    let mut garbled = 0usize;
    let mut total_non_ws = 0usize;
    let mut normal_alpha_or_cjk = 0usize;
    for ch in s.chars() {
        if ch.is_whitespace() {
            continue;
        }
        total_non_ws += 1;
        if matches!(ch, '★' | '■' | '\u{fffd}') {
            garbled += 1;
        } else if ch.is_alphanumeric() {
            normal_alpha_or_cjk += 1;
        }
    }
    garbled >= 3 && (normal_alpha_or_cjk == 0 || garbled * 2 >= total_non_ws)
}

fn normalize_youdao_dir_token(tok: &str) -> &str {
    match tok {
        "zh" | "zh-cn" | "zh-chs" | "zh-hans" => "zh",
        "zh-tw" | "zh-cht" | "zh-hant" => "zh-cht",
        other => other,
    }
}

fn youdao_fanyi_direction_matches(fanyi_type: &str, expected: (&str, &str)) -> bool {
    let lower = fanyi_type.trim().to_ascii_lowercase();
    let Some((src, dst)) = lower.split_once('2') else {
        return true;
    };
    normalize_youdao_dir_token(src) == expected.0 && normalize_youdao_dir_token(dst) == expected.1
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

fn parse_youdao_web(
    v: &Value,
    expected_dir: Option<(&str, &str)>,
) -> Result<String, TranslateError> {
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
            if let (Some(exp), Some(actual)) =
                (expected_dir, v.pointer("/fanyi/type").and_then(Value::as_str))
            {
                if !youdao_fanyi_direction_matches(actual, exp) {
                    return Err(TranslateError::Message(format!(
                        "有道翻译返回方向不符: 期望 {}2{}，实际 {actual}",
                        exp.0, exp.1
                    )));
                }
            }
            if is_garbled_youdao(t) {
                return Err(TranslateError::Message(
                    "有道翻译返回乱码或未清理的内部标记".into(),
                ));
            }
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
            let joined = lines.join("\n");
            if is_garbled_youdao(&joined) {
                return Err(TranslateError::Message(
                    "有道翻译返回乱码或未清理的内部标记".into(),
                ));
            }
            return Ok(joined);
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
    let joined = parts.join("\n");
    if is_garbled_youdao(&joined) {
        return Err(TranslateError::Message(
            "有道翻译返回乱码或未清理的内部标记".into(),
        ));
    }
    Ok(joined)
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
                let (le, expected_dir) = resolve_youdao_direction(&text, &from, &to)?;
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
                Ok((parse_youdao_web(&data, Some(expected_dir))?, None))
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
        assert_eq!(yandex_lang_pair_checked("auto", "zh-CHS").unwrap(), "zh");
        assert_eq!(yandex_lang_pair_checked("en", "zh-CN").unwrap(), "en-zh");
        assert!(yandex_lang_pair_checked("auto", "zh-CHT").is_err());
        assert!(yandex_lang_pair_checked("en", "zh-TW").is_err());
        assert!(yandex_lang_pair_checked("en", "zh-HK").is_err());
        assert!(yandex_lang_pair_checked("zh-HK", "en").is_err());
        assert!(parse_yandex(&json!({"code": 200, "text": []})).is_err());
    }

    #[test]
    fn parse_volcengine_and_youdao_web() {
        assert_eq!(
            parse_volcengine(&json!({"translation": "你好世界", "detected_language": "en"})).unwrap(),
            ("你好世界".into(), Some("en".into()))
        );
        assert_eq!(
            parse_volcengine(&json!({"translation": "你好"})).unwrap(),
            ("你好".into(), None)
        );
        assert!(parse_volcengine(&json!({"base_resp": {"status_code": 1, "status_message": "err"}})).is_err());
        assert!(volcengine_check_target("zh-HK").is_err());
        assert!(volcengine_check_target("zh-hk").is_err());
        assert!(volcengine_check_target("zh-CHT").is_ok());

        let (sign, time) = youdao_web_sign("hello");
        assert_eq!(sign.len(), 32);
        assert_eq!(time, ("hellowebdict".len()) % 10);
        assert_eq!(
            parse_youdao_web(&json!({"fanyi": {"type": "en2zh-CHS", "tran": "你好"}}), Some(("en", "zh"))).unwrap(),
            "你好"
        );
        assert!(
            parse_youdao_web(&json!({"fanyi": {"type": "en2zh-CHS", "tran": "你好"}}), Some(("ja", "zh"))).is_err()
        );
        assert!(
            parse_youdao_web(&json!({"fanyi": {"type": "en2zh-CHS", "tran": "★★★★★★★★★。"}}), Some(("en", "zh"))).is_err()
        );
        assert!(
            parse_youdao_web(&json!({"fanyi": {"type": "en2zh-CHS", "tran": "■■■■■■■■■【翻译】"}}), Some(("en", "zh"))).is_err()
        );
        assert!(
            parse_youdao_web(&json!({"fanyi": {"type": "pt2zh-CHS", "tran": "Hoje est<s:1> muito"}}), Some(("pt", "zh"))).is_err()
        );
        assert!(
            parse_youdao_web(&json!({"fanyi": {"type": "tr2zh-CHS", "tran": "bug<e:1>n"}}), None).is_err()
        );
        assert_eq!(
            parse_youdao_web(&json!({"ec": {"word": {"trs": [{"pos": "n.", "tran": "苹果"}]}}}), Some(("en", "zh"))).unwrap(),
            "n. 苹果"
        );
    }

    #[test]
    fn youdao_lang_detection_and_whitelist() {
        assert_eq!(infer_youdao_lang("今日はとてもいい天気です。公園へ散歩に行きましょう。"), "ja");
        assert_eq!(infer_youdao_lang("日本語の翻訳テスト"), "ja");
        assert_eq!(infer_youdao_lang("오늘은 날씨가 정말 좋습니다."), "ko");
        assert_eq!(infer_youdao_lang("今天天气真不错。"), "zh");
        assert_eq!(infer_youdao_lang("Hello world."), "en");
        assert_eq!(infer_youdao_lang("C'est un cœur magnifique."), "fr");
        assert_eq!(infer_youdao_lang("Bonjour tout le monde. C'est un très beau jour."), "");
        assert_eq!(infer_youdao_lang("Die Straße ist lang."), "de");
        assert_eq!(
            infer_youdao_lang("Guten Tag! Das Wetter ist heute wunderbar und die Sonne scheint."),
            ""
        );
        assert_eq!(infer_youdao_lang("Bonjour tout le monde, comment allez vous?"), "");
        assert_eq!(infer_youdao_lang("Hola amigos, buenos dias para todos."), "");
        assert_eq!(infer_youdao_lang("This is a simple English sentence for testing."), "en");
        assert_eq!(infer_youdao_lang("مرحبا بالجميع!"), "ar");
        assert_eq!(infer_youdao_lang("Привет всем!"), "ru");
        assert_eq!(infer_youdao_lang("Привіт усім!"), "uk");
        assert_eq!(infer_youdao_lang("สวัสดีทุกคน"), "th");

        assert_eq!(
            resolve_youdao_direction("今日はとてもいい天気です。", "auto", "zh-CHS").unwrap(),
            ("ja", ("ja", "zh"))
        );
        assert_eq!(
            resolve_youdao_direction("你好", "auto", "en").unwrap(),
            ("en", ("zh", "en"))
        );
        assert!(resolve_youdao_direction("오늘은 날씨가 좋습니다.", "auto", "en").is_err());
        assert!(resolve_youdao_direction("Hello world.", "en", "fr").is_err());
        assert!(resolve_youdao_direction("Hello world.", "en", "zh-CHT").is_err());
        assert!(resolve_youdao_direction("Hello world.", "en", "zh-HK").is_err());
        assert!(resolve_youdao_direction("你好", "zh-CHS", "ar").is_err());
        assert!(resolve_youdao_direction("مرحبا", "auto", "zh-CHS").is_err());
        assert!(resolve_youdao_direction("Bonjour tout le monde. C'est un très beau jour.", "auto", "zh-CHS").is_err());
        assert!(resolve_youdao_direction("Guten Tag! Das Wetter ist heute wunderbar und die Sonne scheint.", "auto", "zh-CHS").is_err());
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
