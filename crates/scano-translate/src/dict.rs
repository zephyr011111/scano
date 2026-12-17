use super::*;

#[derive(Debug)]
pub struct DictEntry {
    pub word: String,
    pub uk_phone: Option<String>,
    pub us_phone: Option<String>,
    pub uk_speech_url: Option<String>,
    pub us_speech_url: Option<String>,
    pub definitions: Vec<(String,String)>,
    pub examples: Vec<(String,String)>,
}

pub struct YoudaoDictClient(Client);

impl YoudaoDictClient {
    pub fn new() -> Result<Self,TranslateError> { Ok(Self(client().build()?)) }

    pub async fn lookup(&self,word: &str) -> Result<DictEntry,TranslateError> {
        let v = self.0.get("https://dict.youdao.com/jsonapi?xmlVersion=5.1&jsonversion=2")
            .query(&[("q",word)]).send().await?.error_for_status()?.json().await?;
        parse(word,&v)
    }
}

fn items(v: &Value) -> impl Iterator<Item=&Value> {
    v.as_array().into_iter().flatten()
}

fn speech(s: &str) -> Option<String> {
    let mut url = reqwest::Url::parse("https://dict.youdao.com/dictvoice").ok()?;
    let (audio,kind) = s.split_once("&type=").unwrap_or((s,""));
    url.query_pairs_mut().append_pair("audio",audio);
    if !kind.is_empty() { url.query_pairs_mut().append_pair("type",kind); }
    Some(url.to_string())
}

pub(super) fn parse(word: &str,v: &Value) -> Result<DictEntry,TranslateError> {
    let w = v.pointer("/ec/word/0").ok_or(TranslateError::Invalid("Youdao dictionary"))?;
    let mut definitions = Vec::new();
    for row in items(&w["trs"]) {
        for tr in items(&row["tr"]) {
            for s in items(&tr["l"]["i"]).filter_map(Value::as_str) {
                let (pos,meaning) = s.split_once('.')
                    .filter(|(p,_)|p.chars().all(|c|c.is_ascii_alphabetic()))
                    .map_or((String::new(),s),|(p,m)|(format!("{p}."),m));
                definitions.push((pos,meaning.trim().into()));
            }
        }
    }
    let examples = items(&v["blng_sents_part"]["sentence-pair"]).filter_map(|p| {
        Some((p["sentence"].as_str()?.into(),p["sentence-translation"].as_str()?.into()))
    }).collect();
    Ok(DictEntry {
        word: w["return-phrase"].as_str().unwrap_or(word).into(),
        uk_phone: w["ukphone"].as_str().map(String::from),
        us_phone: w["usphone"].as_str().map(String::from),
        uk_speech_url: w["ukspeech"].as_str().and_then(speech),
        us_speech_url: w["usspeech"].as_str().and_then(speech),
        definitions,examples,
    })
}
