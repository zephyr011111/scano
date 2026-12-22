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
fn encode(s: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char)
        } else { write!(out,"%{b:02X}").unwrap() }
    }
    out
}
fn canonical(params: &BTreeMap<&str, &str>) -> String {
    params.iter().map(|(k, v)|
                    format!("{}={}",encode(k),encode(v))).collect::<Vec<_>>().join("&")
}
fn aliyun_sign(key: &str, query: &str) -> String {
    let mut mac =
        Hmac::<sha1::Sha1>::new_from_slice(format!("{key}&").as_bytes()).expect("HMAC accepts any key length");
    mac.update(format!("POST&%2F&{}",encode(query)).as_bytes());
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
    format!("{query}&Signature={}",encode(&aliyun_sign(key,&query)))
}
fn lang(code: &str, kind: Kind) -> String {
    let code =
        match google_lang(code) {
            "zh-CN" | "zh" => "zh",
            "zh-TW" => "zh-TW",
            s => s,
        };
    match (kind, code) {
        (Kind::DeepL, "zh-TW") => "ZH-HANT".into(),
        (Kind::DeepL, _) => code.to_ascii_uppercase(),
        (Kind::YoudaoCloud, "zh") => "zh-CHS".into(),
        (Kind::YoudaoCloud, "zh-TW") => "zh-CHT".into(),
        (Kind::Baidu, "zh-TW") => "cht".into(),
        (Kind::Baidu, "ja") => "jp".into(),
        (Kind::Baidu, "ko") => "kor".into(),
        (Kind::Baidu, "fr") => "fra".into(),
        (Kind::Baidu, "es") => "spa".into(),
        _ => code.into(),
    }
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
                let rows =
                    v["translations"].as_array().filter(|a|
                                    !a.is_empty()).ok_or_else(err)?;
                for row in rows { out.translations.push(text(&row["text"])?) }
                rows[0]["detected_source_language"].as_str()
            }
            Kind::YoudaoCloud if v["errorCode"] == "0" || v["errorCode"] == 0
                => {
                out.translations.push(text(&v["translation"][0])?);
                v["l"].as_str().and_then(|s| s.split_once('2')).map(|p| p.0)
            }
            Kind::Baidu => {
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
                out.translations.push(text(&v["Response"]["TargetText"])?);
                v["Response"]["Source"].as_str()
            }
            Kind::Aliyun if v["Code"] == "200" || v["Code"] == 200 => {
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
        for batch in r.texts.chunks(50) {
            let mut body =
                json!({"text":batch,"target_lang":lang(&r.to,Kind::DeepL)});
            if !r.from.is_empty() && r.from != "auto" {
                body["source_lang"] =
                    json!(lang(&r.from,Kind::DeepL).split('-').next())
            }
            let req =
                self.http.post(endpoint(&self.key)).header("Authorization",
                        format!("DeepL-Auth-Key {}",self.key)).json(&body);
            let before = out.translations.len();
            parse(Kind::DeepL, &auth::send(req).await?, &mut out)?;
            if out.translations.len() != before + batch.len() {
                return Err(TranslateError::Invalid("DeepL"))
            }
        }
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
        let req =
            match kind {
                Kind::YoudaoCloud => {
                    let mut form = auth::youdao(&self.id, &self.key, q);
                    form.extend([("q", q.into()), ("from", from.into()),
                                ("to", to.into())]);
                    self.http.post("https://openapi.youdao.com/api").form(&form)
                }
                Kind::Baidu => {
                    let token =
                        self.cache.token(&self.http, &self.id,
                                            &self.key).await?.ok_or(TranslateError::Invalid("Baidu OAuth"))?;
                    self.http.post("https://aip.baidubce.com/rpc/2.0/mt/texttrans/v1").query(&[("access_token",
                                            token)]).json(&json!({"q":q,"from":from,"to":to}))
                }
                Kind::Tencent =>
                    auth::tencent(&self.http, &self.id, &self.key, "tmt",
                        "TextTranslate", "2018-03-21",
                        json!({"SourceText":q,"Source":from,"Target":to,"ProjectId":0})),
                Kind::Aliyun =>
                    self.http.post("https://mt.cn-hangzhou.aliyuncs.com/").header("Content-Type",
                            "application/x-www-form-urlencoded").body(aliyun_body(&self.id,
                            &self.key, q, from, to)),
                _ => return Err(TranslateError::Invalid("provider")),
            };
        Ok(auth::send(req).await?)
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
            Kind::TransmartFree => Arc::new(TransmartFreeTranslator::new().ok()?),
            Kind::VolcengineFree => Arc::new(VolcengineFreeTranslator::new().ok()?),
            Kind::YoudaoWebFree => Arc::new(YoudaoWebFreeTranslator::new().ok()?),
            Kind::IcibaFree => Arc::new(IcibaFreeTranslator::new().ok()?),
            Kind::YandexFree => Arc::new(YandexFreeTranslator::new().ok()?),
            Kind::LocalLlama => Arc::new(LocalLlamaTranslator::new(
                profile.endpoint.as_deref().unwrap_or_default(),
                profile.model.as_deref().unwrap_or_default()).ok()?),
            Kind::LocalNmt => Arc::new(LocalNmtTranslator::new(
                profile.endpoint.as_deref().unwrap_or_default()).ok()?),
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
    fn profiles() {
        for kind in
            [Kind::YoudaoCloud, Kind::Tencent, Kind::Baidu, Kind::Aliyun] {
            let profile = TranslateProfile::new("test", kind);
            assert!(build_translator(&profile,None).is_none());
            assert!(build_translator(&profile,Some("id:key")).is_some());
        }
    }
}
