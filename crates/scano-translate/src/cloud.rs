use super::*;
use scano_core::config::TranslateProviderKind as Kind;
use scano_cloud_auth as auth;
use base64::{
    Engine, engine::general_purpose::STANDARD,
};
use hmac::{Mac, Hmac};
use std::{collections::BTreeMap, time::Instant};
use time::OffsetDateTime;

fn endpoint(key: &str) -> &'static str {
    if key.ends_with(":fx") {
        "https://api-free.deepl.com/v2/translate"
    } else { "https://api.deepl.com/v2/translate" }
}
fn canonical(params: &BTreeMap<&str, &str>) -> String {
    params.iter().map(|(k, v)|
                    format!("{}={}", url_encode(k), url_encode(v))).collect::<Vec<_>>().join("&")
}
fn aliyun_sign(key: &str, query: &str) -> String {
    let mut mac =
        Hmac::<sha1::Sha1>::new_from_slice(format!("{key}&").as_bytes()).expect("HMAC accepts any key length");
    mac.update(format!("POST&%2F&{}", url_encode(query)).as_bytes());
    STANDARD.encode(mac.finalize().into_bytes())
}
fn aliyun_body(id: &str, key: &str, q: &str, from: &str, to: &str) -> String {
    let now = OffsetDateTime::now_utc();
    let timestamp =
        format!("{}T{:02}:{:02}:{:02}Z",now.date(),now.hour(),now.minute(),now.second());
    let nonce = uuid::Uuid::new_v4().to_string();
    let query =
        canonical(&BTreeMap::from([("Action", "TranslateGeneral"),
                            ("Version", "2018-10-12"), ("Format", "JSON"),
                            ("AccessKeyId", id), ("SignatureMethod", "HMAC-SHA1"),
                            ("Timestamp", &timestamp), ("SignatureVersion", "1.0"),
                            ("SignatureNonce", &nonce), ("FormatType", "text"),
                            ("SourceLanguage", from), ("TargetLanguage", to),
                            ("SourceText", q), ("Scene", "general")]));
    format!("{query}&Signature={}", url_encode(&aliyun_sign(key, &query)))
}
fn lang(code: &str, kind: Kind) -> String {
    let trimmed = code.trim();
    let lower = trimmed.to_ascii_lowercase().replace('_', "-");
    let norm = match lower.as_str() {
        "zh-chs" | "zh-hans" | "zh-cn" | "zh" => "zh",
        "zh-cht" | "zh-hant" | "zh-tw" => "zh-TW",
        // Map zh-HK to Traditional Chinese per provider; keep Cantonese explicit as "yue".
        "zh-hk" => "zh-HK",
        "yue" => "yue",
        _ => trimmed,
    };
    match (kind, norm) {
        (Kind::DeepL, "zh") => "ZH-HANS".into(),
        (Kind::DeepL, "zh-TW") | (Kind::DeepL, "zh-HK") => "ZH-HANT".into(),
        (Kind::DeepL, c) if c.eq_ignore_ascii_case("en") => "EN-US".into(),
        (Kind::DeepL, c) if c.eq_ignore_ascii_case("pt") => "PT-PT".into(),
        (Kind::DeepL, c) => c.to_ascii_uppercase(),
        (Kind::YoudaoCloud, "zh") => "zh-CHS".into(),
        (Kind::YoudaoCloud, "zh-TW") | (Kind::YoudaoCloud, "zh-HK") => "zh-CHT".into(),
        (Kind::Baidu, "zh-TW") | (Kind::Baidu, "zh-HK") => "cht".into(),
        (Kind::Baidu, "yue") => "yue".into(),
        (Kind::Baidu, "ja") => "jp".into(),
        (Kind::Baidu, "ko") => "kor".into(),
        (Kind::Baidu, "fr") => "fra".into(),
        (Kind::Baidu, "es") => "spa".into(),
        (Kind::Baidu, "ar") => "ara".into(),
        (Kind::Baidu, "vi") => "vie".into(),
        (Kind::Baidu, "ro") => "rom".into(),
        (Kind::Baidu, "sv") => "swe".into(),
        (Kind::Baidu, "bg") => "bul".into(),
        (Kind::Baidu, "da") => "dan".into(),
        (Kind::Baidu, "et") => "est".into(),
        (Kind::Baidu, "fi") => "fin".into(),
        (Kind::Aliyun, "zh-TW") | (Kind::Aliyun, "zh-HK") => "zh-tw".into(),
        (Kind::Tencent, "zh-HK") => "zh-TW".into(),
        (_, c) => c.into(),
    }
}

async fn send_cloud_json(req: reqwest::RequestBuilder, provider: &str) -> Result<Value, TranslateError> {
    let resp = req.send().await.map_err(reqwest::Error::without_url)?;
    let status = resp.status();
    let body = resp.text().await.map_err(reqwest::Error::without_url)?;
    let parsed = serde_json::from_str::<Value>(&body).ok();
    if !status.is_success() {
        if let Some(v) = parsed.as_ref() {
            let detail = v
                .get("message")
                .or_else(|| v.get("Message"))
                .or_else(|| v.get("error_msg"))
                .and_then(Value::as_str);
            let code = v
                .get("Code")
                .or_else(|| v.get("error_code"))
                .and_then(|c| c.as_str().map(String::from).or_else(|| c.as_i64().map(|n| n.to_string())));
            if detail.is_some() || code.is_some() {
                return Err(TranslateError::Message(format!(
                    "{provider} HTTP {status}{}: {}",
                    code.map(|c| format!(" ({c})")).unwrap_or_default(),
                    detail.unwrap_or("")
                )));
            }
        }
        let preview: String = body.trim().chars().take(200).collect();
        return Err(TranslateError::Message(format!("{provider} HTTP {status}: {preview}")));
    }
    parsed.ok_or_else(|| {
        let preview: String = body.trim().chars().take(200).collect();
        TranslateError::Message(format!("{provider} 无效 JSON: {preview}"))
    })
}

fn value_code_str(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
        .or_else(|| v.as_i64().map(|n| n.to_string()))
}

fn parse(kind: Kind, v: &Value, out: &mut TranslateResponse)
    -> Result<(), TranslateError> {
    let err = || TranslateError::Invalid("cloud translation");
    let text =
        |v: &Value|
            v.as_str().filter(|s|
                            !s.trim().is_empty()).map(str::to_owned).ok_or_else(err);
    let detected =
        match kind {
            Kind::DeepL => {
                if let Some(msg) = v.get("message").and_then(Value::as_str) {
                    return Err(TranslateError::Message(format!("DeepL 错误: {msg}")));
                }
                let rows =
                    v["translations"].as_array().filter(|a|
                                    !a.is_empty()).ok_or_else(err)?;
                for row in rows { out.translations.push(text(&row["text"])?) }
                rows[0]["detected_source_language"].as_str()
            }
            Kind::YoudaoCloud => {
                if let Some(code) = value_code_str(&v["errorCode"])
                    && code != "0"
                {
                    return Err(TranslateError::Message(format!("有道智云错误({code})")));
                }
                if v["errorCode"] != "0" && v["errorCode"] != 0 {
                    return Err(err());
                }
                out.translations.push(text(&v["translation"][0])?);
                v["l"].as_str().and_then(|s| s.split_once('2')).map(|p| p.0)
            }
            Kind::Baidu => {
                if let Some(code) = value_code_str(&v["error_code"]) {
                    let msg = v["error_msg"].as_str().unwrap_or("unknown error");
                    return Err(TranslateError::Message(format!("百度翻译错误({code}): {msg}")));
                }
                let rows =
                    v["result"]["trans_result"].as_array().filter(|a|
                                    !a.is_empty()).ok_or_else(err)?;
                let parts =
                    rows.iter().map(|r|
                                    text(&r["dst"])).collect::<Result<Vec<_>, _>>()?;
                out.translations.push(parts.join("\n"));
                v["result"]["from"].as_str()
            }
            Kind::Tencent => {
                if let Some(e) = v.pointer("/Response/Error").and_then(Value::as_object) {
                    let code = e.get("Code").and_then(value_code_str).unwrap_or_else(|| "unknown".into());
                    let msg = e.get("Message").and_then(Value::as_str).unwrap_or("unknown error");
                    return Err(TranslateError::Message(format!("腾讯云翻译错误({code}): {msg}")));
                }
                out.translations.push(text(&v["Response"]["TargetText"])?);
                v["Response"]["Source"].as_str()
            }
            Kind::Aliyun => {
                if let Some(code) = value_code_str(&v["Code"])
                    && code != "200"
                {
                    let msg = v["Message"].as_str().unwrap_or("unknown error");
                    return Err(TranslateError::Message(format!("阿里云翻译错误({code}): {msg}")));
                }
                if v["Code"] != "200" && v["Code"] != 200 {
                    return Err(err());
                }
                out.translations.push(text(&v["Data"]["Translated"])?);
                v["Data"]["DetectedLanguage"].as_str()
            }
            _ => return Err(err()),
        };
    if out.detected_source_lang.is_none() {
        out.detected_source_lang = detected.map(String::from)
    }
    Ok(())
}

pub struct DeepLTranslator {
    http: Client,
    key: String,
}
impl DeepLTranslator {
    pub fn new(key: String) -> Result<Self, TranslateError> {
        Ok(Self { http: client().build()?, key })
    }
}
#[async_trait]
impl Translator for DeepLTranslator {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        let mut out = response("deepl", "DeepL");
        if r.texts.is_empty() {
            return Ok(out);
        }
        let active: Vec<usize> = r
            .texts
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!s.trim().is_empty()).then_some(i))
            .collect();
        if active.is_empty() {
            out.translations = r.texts.clone();
            return Ok(out);
        }
        let mut results = r.texts.clone();
        for idx_batch in active.chunks(50) {
            let texts: Vec<&str> = idx_batch.iter().map(|&i| r.texts[i].as_str()).collect();
            let mut body =
                json!({"text": texts, "target_lang": lang(&r.to, Kind::DeepL)});
            if !r.from.is_empty() && r.from != "auto" {
                body["source_lang"] =
                    json!(lang(&r.from, Kind::DeepL).split('-').next())
            }
            let req =
                self.http.post(endpoint(&self.key)).header("Authorization",
                        format!("DeepL-Auth-Key {}", self.key)).json(&body);
            let before = out.translations.len();
            let v = send_cloud_json(req, "DeepL").await?;
            parse(Kind::DeepL, &v, &mut out)?;
            if out.translations.len() != before + idx_batch.len() {
                return Err(TranslateError::Invalid("DeepL"))
            }
            let batch_out: Vec<String> = out.translations.drain(before..).collect();
            for (&idx, text) in idx_batch.iter().zip(batch_out) {
                results[idx] = text;
            }
        }
        out.translations = results;
        Ok(out)
    }
}

struct Cloud {
    http: Client,
    id: String,
    key: String,
    cache: auth::TokenCache,
}
impl Cloud {
    async fn request(&self, kind: Kind, q: &str, from: &str, to: &str)
        -> Result<Value, TranslateError> {
        let (req, provider) =
            match kind {
                Kind::YoudaoCloud => {
                    let mut form = auth::youdao(&self.id, &self.key, q);
                    form.extend([("q", q.into()), ("from", from.into()),
                                ("to", to.into())]);
                    (self.http.post("https://openapi.youdao.com/api").form(&form), "有道智云")
                }
                Kind::Baidu => {
                    let token =
                        self.cache.token(&self.http, &self.id,
                                            &self.key).await?.ok_or(TranslateError::Invalid("Baidu OAuth"))?;
                    (self.http.post("https://aip.baidubce.com/rpc/2.0/mt/texttrans/v1").query(&[("access_token",
                                            token)]).json(&json!({"q":q,"from":from,"to":to})), "百度翻译")
                }
                Kind::Tencent =>
                    (auth::tencent(&self.http, &self.id, &self.key, "tmt",
                        "TextTranslate", "2018-03-21",
                        json!({"SourceText":q,"Source":from,"Target":to,"ProjectId":0})), "腾讯云翻译"),
                Kind::Aliyun =>
                    (self.http.post("https://mt.cn-hangzhou.aliyuncs.com/").header("Content-Type",
                            "application/x-www-form-urlencoded").body(aliyun_body(&self.id,
                            &self.key, q, from, to)), "阿里云翻译"),
                _ => return Err(TranslateError::Invalid("provider")),
            };
        send_cloud_json(req, provider).await
    }
    async fn translate(&self, kind: Kind, r: &TranslateRequest,
        mut out: TranslateResponse) -> Response {
        let from = lang(&r.from, kind);
        let to = lang(&r.to, kind);
        for q in &r.texts {
            if q.trim().is_empty() {
                out.translations.push(q.clone());
                continue
            }
            let v = self.request(kind, q, &from, &to).await?;
            parse(kind, &v, &mut out)?;
        }
        Ok(out)
    }
}

macro_rules! translator {
    ($ty:ident,$kind:ident,$id:literal,$name:literal)=>{
        pub struct $ty(Cloud); impl
        $ty{
            pub fn
            new(id:String,key:String)->Result<Self,TranslateError>{
                Ok(Self(Cloud{http:client().build()?,id,key,cache:Default::default()}))
            }
        } #[async_trait] impl Translator for
        $ty{
            async fn
            translate(&self,r:&TranslateRequest)->Response{
                self.0.translate(Kind::$kind,r,response($id,$name)).await
            }
        }
    };
}
translator!(YoudaoCloudTranslator,YoudaoCloud,"youdao-cloud","有道智云");
translator!(BaiduTranslator,Baidu,"baidu","百度");
translator!(TencentTranslator,Tencent,"tencent","腾讯云");
translator!(AliyunTranslator,Aliyun,"aliyun","阿里云");

/// Two-part credentials use ID:Secret. DeepL and OpenAI accept a single key.
pub fn build_translator(profile: &TranslateProfile, secret: Option<&str>)
    -> Option<Arc<dyn Translator>> {
    let key = secret.unwrap_or_default().trim();
    Some(match profile.provider {
            Kind::GoogleFree => Arc::new(GoogleFreeTranslator::new().ok()?),
            Kind::BingFree => Arc::new(BingFreeTranslator::new().ok()?),
            Kind::BilibiliFree => Arc::new(BilibiliFreeTranslator::new(
                profile.endpoint.as_deref(),
                profile.model.as_deref()).ok()?),
            Kind::MicrosoftFree => Arc::new(MicrosoftFreeTranslator::new().ok()?),
            Kind::VolcengineFree => Arc::new(VolcengineFreeTranslator::new().ok()?),
            Kind::YoudaoWebFree => Arc::new(YoudaoWebFreeTranslator::new().ok()?),
            Kind::YandexFree => Arc::new(YandexFreeTranslator::new().ok()?),
            Kind::TransmartFree | Kind::IcibaFree | Kind::LocalLlama | Kind::LocalNmt => return None,
            Kind::OpenAiCompat =>
                Arc::new(OpenAiCompatTranslator::new(profile.endpoint.as_deref()?,
                                key.into(), profile.model.clone()?, String::new()).ok()?),
            Kind::DeepL if !key.is_empty() =>
                Arc::new(DeepLTranslator::new(key.into()).ok()?),
            kind => {
                let (id, key) = key.split_once(':')?;
                if id.trim().is_empty() || key.trim().is_empty() {
                    return None
                }
                let (id, key) = (id.trim().to_owned(), key.trim().to_owned());
                match kind {
                    Kind::YoudaoCloud =>
                        Arc::new(YoudaoCloudTranslator::new(id, key).ok()?),
                    Kind::Baidu =>
                        Arc::new(BaiduTranslator::new(id, key).ok()?),
                    Kind::Tencent =>
                        Arc::new(TencentTranslator::new(id, key).ok()?),
                    Kind::Aliyun =>
                        Arc::new(AliyunTranslator::new(id, key).ok()?),
                    _ => return None,
                }
            }
        })
}
pub async fn probe_profile(profile: &TranslateProfile, secret: Option<&str>)
    -> Result<u64, TranslateError> {
    let engine =
        build_translator(profile,
                    secret).ok_or_else(||
                    TranslateError::Unavailable(profile.id.clone()))?;
    let start = Instant::now();
    engine.translate(&TranslateRequest {
                        texts: vec!["hello".into()],
                        from: "auto".into(),
                        to: "zh-CHS".into(),
                    }).await?;
    Ok(start.elapsed().as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn v3_signature() {
        assert_eq!(auth::v3("id","key","0123456789中1234567890","salt","1"),"536cecbf4fc85ea0bd5266da7be6652752192b22414e285938945eab1965cac1");
    }
    #[test]
    fn tc3_signature() {
        assert_eq!(auth::tc3("key","tmt","{}",OffsetDateTime::UNIX_EPOCH),"a50167c8e86dbf987604ffa129dec30fca374fbb01f1d49631d9864d72069d95");
    }
    #[test]
    fn rpc_signature() {
        let query = canonical(&BTreeMap::from([("B", "2"), ("A", "a *~")]));
        assert_eq!(query,"A=a%20%2A~&B=2");
        assert_eq!(aliyun_sign("key",&query),"+MYgb2QKVVIgbcSUlVmOuMJTBuA=");
    }
    #[test]
    fn deepl_endpoints() {
        assert_eq!(endpoint("k:fx"),"https://api-free.deepl.com/v2/translate");
        assert_eq!(endpoint("k:fx1"),"https://api.deepl.com/v2/translate");
    }
    #[test]
    fn deepl_batch() {
        let mut out = TranslateResponse::default();
        parse(Kind::DeepL,
                &json!({"translations":[{"text":"甲","detected_source_language":"EN"},{"text":"乙"}]}),
                &mut out).unwrap();
        assert_eq!(out.translations,["甲","乙"]);
        assert_eq!(out.detected_source_lang.as_deref(),Some("EN"));
    }
    #[test]
    fn single_responses() {
        for (kind, v) in
            [(Kind::YoudaoCloud,
                        json!({"errorCode":"0","translation":["你好"],"l":"en2zh-CHS"})),
                    (Kind::Tencent,
                        json!({"Response":{"TargetText":"你好","Source":"en"}})),
                    (Kind::Baidu,
                        json!({"result":{"trans_result":[{"dst":"你好"}]}})),
                    (Kind::Aliyun,
                        json!({"Code":"200","Data":{"Translated":"你好"}}))] {
            let mut out = TranslateResponse::default();
            parse(kind, &v, &mut out).unwrap();
            assert_eq!(out.translations,["你好"]);
            assert!(parse(kind,&json!({}),&mut out).is_err());
        }
    }
    #[test]
    fn cloud_lang_mappings() {
        assert_eq!(lang("ar", Kind::Baidu), "ara");
        assert_eq!(lang("vi", Kind::Baidu), "vie");
        assert_eq!(lang("ja", Kind::Baidu), "jp");
        assert_eq!(lang("ko", Kind::Baidu), "kor");
        assert_eq!(lang("zh-CHT", Kind::Baidu), "cht");
        assert_eq!(lang("zh-TW", Kind::Baidu), "cht");
        assert_eq!(lang("zh-HK", Kind::Baidu), "cht");
        assert_eq!(lang("yue", Kind::Baidu), "yue");
        assert_eq!(lang("zh-CHT", Kind::Aliyun), "zh-tw");
        assert_eq!(lang("zh-TW", Kind::Aliyun), "zh-tw");
        assert_eq!(lang("zh-HK", Kind::Aliyun), "zh-tw");
        assert_eq!(lang("zh-HK", Kind::YoudaoCloud), "zh-CHT");
        assert_eq!(lang("zh-CHS", Kind::YoudaoCloud), "zh-CHS");
        assert_eq!(lang("en", Kind::DeepL), "EN-US");
        assert_eq!(lang("en-GB", Kind::DeepL), "EN-GB");
        assert_eq!(lang("pt", Kind::DeepL), "PT-PT");
        assert_eq!(lang("pt-BR", Kind::DeepL), "PT-BR");
        assert_eq!(lang("zh-CHS", Kind::DeepL), "ZH-HANS");
        assert_eq!(lang("zh-CHT", Kind::DeepL), "ZH-HANT");
        assert_eq!(lang("zh-HK", Kind::DeepL), "ZH-HANT");
    }

    #[test]
    fn cloud_error_passthrough() {
        let mut out = TranslateResponse::default();
        let err = parse(
            Kind::Baidu,
            &json!({"error_code": "58001", "error_msg": "INVALID_TO_PARAM"}),
            &mut out,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("58001") && err.contains("INVALID_TO_PARAM"), "{err}");

        let err = parse(
            Kind::Tencent,
            &json!({"Response": {"Error": {"Code": "UnsupportedOperation.UnsupportedLanguage", "Message": "bad lang"}}}),
            &mut out,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("UnsupportedLanguage") && err.contains("bad lang"), "{err}");

        let err = parse(
            Kind::YoudaoCloud,
            &json!({"errorCode": "108"}),
            &mut out,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("108"), "{err}");

        let err = parse(
            Kind::Aliyun,
            &json!({"Code": "10003", "Message": "Invalid target"}),
            &mut out,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("10003") && err.contains("Invalid target"), "{err}");

        let err = parse(
            Kind::DeepL,
            &json!({"message": "Value for 'target_lang' not supported."}),
            &mut out,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("target_lang"), "{err}");
    }

    #[test]
    fn profiles() {
        for kind in
            [Kind::YoudaoCloud, Kind::Tencent, Kind::Baidu, Kind::Aliyun] {
            let profile = TranslateProfile::new("test", kind);
            assert!(build_translator(&profile,None).is_none());
            assert!(build_translator(&profile,Some("id:key")).is_some());
        }
    }
}
