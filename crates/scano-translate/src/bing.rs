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
        const SEP: &str = "|||987654321|||";
        // Pack paragraphs into <=950-char batches and dispatch concurrently (1 RTT total).
        let mut batches: Vec<Vec<usize>> = Vec::new();
        let mut cur: Vec<usize> = Vec::new();
        let mut cur_len = 0usize;
        let can_batch = r.texts.iter().all(|s| !s.contains(SEP));
        if can_batch {
            for (i, s) in r.texts.iter().enumerate() {
                let len = s.chars().count();
                if s.trim().is_empty() || len > 900 {
                    if !cur.is_empty() { batches.push(std::mem::take(&mut cur)); cur_len = 0; }
                    batches.push(vec![i]);
                } else {
                    let add = if cur.is_empty() { len } else { len + SEP.len() + 2 };
                    if !cur.is_empty() && cur_len + add > 950 {
                        batches.push(std::mem::take(&mut cur));
                        cur_len = 0;
                    }
                    cur.push(i);
                    cur_len += if cur.len() == 1 { len } else { len + SEP.len() + 2 };
                }
            }
            if !cur.is_empty() { batches.push(cur); }
        } else {
            batches = (0..r.texts.len()).map(|i| vec![i]).collect();
        }
        // Warm session once before fanning out concurrent POSTs.
        let _ = self.ticket().await?;
        let mut results = vec![String::new(); r.texts.len()];
        let mut futs = Vec::with_capacity(batches.len());
        for group in batches {
            let texts = &r.texts;
            futs.push(async move {
                if group.len() > 1 {
                    let joined: String = group.iter().map(|&i| texts[i].as_str())
                        .collect::<Vec<_>>().join(&format!("\n{SEP}\n"));
                    if let Ok((translated, lang)) = self.fetch(r, &joined).await {
                        let parts: Vec<_> = translated.split(SEP).map(|s| s.trim().to_owned()).collect();
                        if parts.len() == group.len() && parts.iter().all(|s| !s.is_empty()) {
                            return Ok((group.into_iter().zip(parts).collect::<Vec<_>>(), lang));
                        }
                    }
                }
                let mut pairs = Vec::with_capacity(group.len());
                let mut detected = None;
                for i in group {
                    let (t, l) = self.translate_one(r, &texts[i]).await?;
                    detected = detected.or(l);
                    pairs.push((i, t));
                }
                Ok::<_, TranslateError>((pairs, detected))
            });
        }
        // Poll all batch futures concurrently using tokio::select!-free join loop via FuturesUnordered?
        // Avoid extra crate: execute up to 4 batches concurrently with tokio::join! or sequential fallback if >4.
        let mut iter = futs.into_iter();
        while let Some(f1) = iter.next() {
            match (iter.next(), iter.next(), iter.next()) {
                (Some(f2), Some(f3), Some(f4)) => {
                    let (r1, r2, r3, r4) = tokio::try_join!(f1, f2, f3, f4)?;
                    for (pairs, lang) in [r1, r2, r3, r4] {
                        out.detected_source_lang = out.detected_source_lang.or(lang);
                        for (i, t) in pairs { results[i] = t; }
                    }
                }
                (Some(f2), Some(f3), None) => {
                    let (r1, r2, r3) = tokio::try_join!(f1, f2, f3)?;
                    for (pairs, lang) in [r1, r2, r3] {
                        out.detected_source_lang = out.detected_source_lang.or(lang);
                        for (i, t) in pairs { results[i] = t; }
                    }
                }
                (Some(f2), None, None) => {
                    let (r1, r2) = tokio::try_join!(f1, f2)?;
                    for (pairs, lang) in [r1, r2] {
                        out.detected_source_lang = out.detected_source_lang.or(lang);
                        for (i, t) in pairs { results[i] = t; }
                    }
                }
                _ => {
                    let (pairs, lang) = f1.await?;
                    out.detected_source_lang = out.detected_source_lang.or(lang);
                    for (i, t) in pairs { results[i] = t; }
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
