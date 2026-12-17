use super::*;
use regex::Regex;
use std::time::Instant;
use tokio::sync::Mutex;

const HOME: &str = "https://cn.bing.com/translator";
const ENDPOINT: &str = "https://cn.bing.com/ttranslatev3";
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

fn capture(html: &str, regex: &str) -> Result<String,TranslateError> {
    Regex::new(regex).expect("static regex").captures(html)
        .map(|c| c[1].to_owned()).ok_or(INVALID)
}

fn session(html: &str) -> Result<Session,TranslateError> {
    let params = capture(html,r"params_AbusePreventionHelper\s*=\s*(\[[^\]]+\])")?;
    let (key,token,ttl): (u64,String,u64) = serde_json::from_str(&params).map_err(|_|INVALID)?;
    Ok(Session {
        ig: capture(html,r#"IG\s*:\s*"([a-zA-Z0-9]+)""#)?,
        iid: capture(html,r#"data-iid="(translator\.\d+)""#)?,
        key: key.to_string(), token, started: Instant::now(),
        ttl: Duration::from_millis(ttl), counter: 0,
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

impl BingFreeTranslator {
    pub fn new() -> Result<Self,TranslateError> {
        Ok(Self { http: client().cookie_store(true).build()?, session: Mutex::new(None) })
    }

    async fn fetch(&self,r: &TranslateRequest,text: &str)
        -> Result<(String,Option<String>),TranslateError> {
        let mut cache = self.session.lock().await;
        for _ in 0..2 {
            if cache.as_ref().is_none_or(|s|s.started.elapsed() >= s.ttl) {
                let html = self.http.get(HOME).send().await?.error_for_status()?.text().await?;
                *cache = Some(session(&html)?);
            }
            let s = cache.as_mut().ok_or(INVALID)?;
            s.counter += 1;
            let iid = format!("{}.{}",s.iid,s.counter);
            let reply = self.http.post(ENDPOINT)
                .header("Referer",HOME)
                .query(&[("isVertical","1"),("IG",s.ig.as_str()),("IID",iid.as_str())])
                .form(&[("fromLang",lang(&r.from)),("to",lang(&r.to)),("text",text),
                    ("key",s.key.as_str()),("token",s.token.as_str())])
                .send().await?;
            let status = reply.status();
            let body = reply.text().await?;
            if body.contains("ShowCaptcha") {
                *cache = None;
                return Err(TranslateError::Captcha);
            }
            let data = serde_json::from_str::<Value>(&body);
            if status.as_u16()==401 || data.as_ref().is_ok_and(|v|v["statusCode"]==401) {
                *cache = None;
                continue;
            }
            if !status.is_success() { return Err(INVALID); }
            return parse(&data.map_err(|_|INVALID)?);
        }
        Err(INVALID)
    }
}

#[async_trait]
impl Translator for BingFreeTranslator {
    async fn translate(&self,r: &TranslateRequest) -> Response {
        let mut out = response("bing","Bing");
        for text in &r.texts {
            let mut result = String::new();
            let mut rest = text.as_str();
            while !rest.is_empty() {
                let end = rest.char_indices().nth(1000).map_or(rest.len(),|(i,_)| i);
                let (part,tail) = rest.split_at(end);
                rest = tail;
                if part.trim().is_empty() { result.push_str(part); continue; }
                let (translated,lang) = self.fetch(r,part).await?;
                result.push_str(&translated);
                out.detected_source_lang = out.detected_source_lang.or(lang);
            }
            out.translations.push(result);
        }
        Ok(out)
    }
}

#[test]
fn session_fields() {
    let s = session(r#"IG:"ABC" data-iid="translator.5024" params_AbusePreventionHelper = [123,"test",3600000]"#).unwrap();
    assert_eq!(s.ttl,Duration::from_secs(3600));
    assert_eq!(s.key,"123");
}
