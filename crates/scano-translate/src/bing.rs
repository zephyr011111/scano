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

const UA: &str = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

impl BingFreeTranslator {
    pub fn new() -> Result<Self,TranslateError> {
        Ok(Self {
            http: Client::builder()
                .timeout(Duration::from_secs(8))
                .user_agent(UA)
                .cookie_store(true)
                .build()?,
            session: Mutex::new(None),
        })
    }

    pub async fn warmup(&self) {
        let _ = self.ticket().await;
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

    async fn fetch(&self,r: &TranslateRequest,text: &str)
        -> Result<(String,Option<String>),TranslateError> {
        for _ in 0..2 {
            let (ig, iid, key, token) = self.ticket().await?;
            let reply = self.http.post(ENDPOINT)
                .header("Referer",HOME)
                .query(&[("isVertical","1"),("IG",ig.as_str()),("IID",iid.as_str())])
                .form(&[("fromLang",lang(&r.from)),("to",lang(&r.to)),("text",text),
                    ("key",key.as_str()),("token",token.as_str())])
                .send().await?;
            let status = reply.status();
            let body = reply.text().await?;
            if body.contains("ShowCaptcha") {
                *self.session.lock().await = None;
                return Err(TranslateError::Captcha);
            }
            let data = serde_json::from_str::<Value>(&body);
            if status.as_u16()==401 || data.as_ref().is_ok_and(|v|v["statusCode"]==401) {
                *self.session.lock().await = None;
                continue;
            }
            if !status.is_success() { return Err(INVALID); }
            return parse(&data.map_err(|_|INVALID)?);
        }
        Err(INVALID)
    }

    async fn translate_one(&self, r: &TranslateRequest, text: &str)
        -> Result<(String, Option<String>), TranslateError> {
        let mut result = String::new();
        let mut detected = None;
        let mut rest = text;
        while !rest.is_empty() {
            let end = rest.char_indices().nth(1000).map_or(rest.len(), |(i, _)| i);
            let (part, tail) = rest.split_at(end);
            rest = tail;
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
    async fn translate(&self,r: &TranslateRequest) -> Response {
        let mut out = response("bing","Bing");
        if r.texts.is_empty() { return Ok(out); }
        // Warm session once before fanning out concurrent per-paragraph POSTs (1 RTT total).
        let _ = self.ticket().await?;
        let mut results = r.texts.clone();
        let mut futs: Vec<_> = r.texts.iter().enumerate()
            .filter(|(_, s)| !s.trim().is_empty())
            .map(|(i, s)| async move {
                let (t, l) = self.translate_one(r, s).await?;
                Ok::<_, TranslateError>((i, t, l))
            })
            .collect();
        let mut iter = futs.drain(..);
        while let Some(f1) = iter.next() {
            match (iter.next(), iter.next(), iter.next(), iter.next()) {
                (Some(f2), Some(f3), Some(f4), Some(f5)) => {
                    for (i, t, l) in [
                        tokio::try_join!(f1, f2, f3, f4, f5).map(|(a,b,c,d,e)| [a,b,c,d,e])?
                    ].into_iter().flatten() {
                        results[i] = t;
                        out.detected_source_lang = out.detected_source_lang.or(l);
                    }
                }
                (Some(f2), Some(f3), Some(f4), None) => {
                    let (a, b, c, d) = tokio::try_join!(f1, f2, f3, f4)?;
                    for (i, t, l) in [a, b, c, d] {
                        results[i] = t;
                        out.detected_source_lang = out.detected_source_lang.or(l);
                    }
                }
                (Some(f2), Some(f3), None, None) => {
                    let (a, b, c) = tokio::try_join!(f1, f2, f3)?;
                    for (i, t, l) in [a, b, c] {
                        results[i] = t;
                        out.detected_source_lang = out.detected_source_lang.or(l);
                    }
                }
                (Some(f2), None, None, None) => {
                    let (a, b) = tokio::try_join!(f1, f2)?;
                    for (i, t, l) in [a, b] {
                        results[i] = t;
                        out.detected_source_lang = out.detected_source_lang.or(l);
                    }
                }
                _ => {
                    let (i, t, l) = f1.await?;
                    results[i] = t;
                    out.detected_source_lang = out.detected_source_lang.or(l);
                }
            }
        }
        out.translations = results;
        Ok(out)
    }
}

#[test]
fn session_fields() {
    let s = session(r#"IG:"ABC" data-iid="translator.5024" params_AbusePreventionHelper = [123,"test",3600000]"#).unwrap();
    assert_eq!(s.ttl,Duration::from_secs(3600));
    assert_eq!(s.key,"123");
}
