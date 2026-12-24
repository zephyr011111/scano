//! Unified dictionary clients:
//! - Cambridge English-Chinese Dictionary (`zyj101511/manggo-cambridge-dictionary`)
//! - Offline ECDICT SQLite (`LeonYew-Ley/manggo-plugin-ecdict`, `stardict.db`)
//! - Youdao Dictionary (fallback)

use super::*;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DictSource {
    Auto,
    Cambridge,
    Youdao,
    Ecdict,
}

#[derive(Debug, Clone)]
pub struct DictEntry {
    pub source: String,
    pub word: String,
    pub uk_phone: Option<String>,
    pub us_phone: Option<String>,
    pub uk_speech_url: Option<String>,
    pub us_speech_url: Option<String>,
    pub definitions: Vec<(String, String)>,
    pub examples: Vec<(String, String)>,
    pub tags: Vec<String>,
    pub forms: Vec<(String, String)>,
}

/// Default local path for offline ECDICT SQLite database (`stardict.db`).
pub fn default_ecdict_path() -> Option<PathBuf> {
    if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA")
            .filter(|s| !s.is_empty())
            .map(|p| PathBuf::from(p).join("Scano").join("stardict.db"))
    } else {
        std::env::var_os("HOME")
            .filter(|s| !s.is_empty())
            .map(|p| PathBuf::from(p).join(".local/share/scano/stardict.db"))
    }
}

// ── 1. Youdao Dictionary ────────────────────────────────────────────────────

pub struct YoudaoDictClient(Client);

impl YoudaoDictClient {
    pub fn new() -> Result<Self, TranslateError> {
        Ok(Self(client().build()?))
    }

    pub async fn lookup(&self, word: &str) -> Result<DictEntry, TranslateError> {
        let v = self
            .0
            .get("https://dict.youdao.com/jsonapi?xmlVersion=5.1&jsonversion=2")
            .query(&[("q", word)])
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        parse(word, &v)
    }
}

fn items(v: &Value) -> impl Iterator<Item = &Value> {
    v.as_array().into_iter().flatten()
}

fn speech(s: &str) -> Option<String> {
    let mut url = reqwest::Url::parse("https://dict.youdao.com/dictvoice").ok()?;
    let (audio, kind) = s.split_once("&type=").unwrap_or((s, ""));
    url.query_pairs_mut().append_pair("audio", audio);
    if !kind.is_empty() {
        url.query_pairs_mut().append_pair("type", kind);
    }
    Some(url.to_string())
}

pub(super) fn parse(word: &str, v: &Value) -> Result<DictEntry, TranslateError> {
    let examples: Vec<(String, String)> = items(&v["blng_sents_part"]["sentence-pair"])
        .filter_map(|p| {
            Some((
                p["sentence"].as_str()?.into(),
                p["sentence-translation"].as_str()?.into(),
            ))
        })
        .collect();

    if let Some(w) = v.pointer("/ec/word/0") {
        let mut definitions = Vec::new();
        for row in items(&w["trs"]) {
            for tr in items(&row["tr"]) {
                for s in items(&tr["l"]["i"]).filter_map(Value::as_str) {
                    let (pos, meaning) = s
                        .split_once('.')
                        .filter(|(p, _)| p.chars().all(|c| c.is_ascii_alphabetic()))
                        .map_or((String::new(), s), |(p, m)| (format!("{p}."), m));
                    definitions.push((pos, meaning.trim().into()));
                }
            }
        }
        return Ok(DictEntry {
            source: "有道词典".into(),
            word: w["return-phrase"].as_str().unwrap_or(word).into(),
            uk_phone: w["ukphone"].as_str().map(String::from),
            us_phone: w["usphone"].as_str().map(String::from),
            uk_speech_url: w["ukspeech"].as_str().and_then(speech),
            us_speech_url: w["usspeech"].as_str().and_then(speech),
            definitions,
            examples,
            tags: Vec::new(),
            forms: Vec::new(),
        });
    }

    // Chinese -> English dictionary entry (`/ce/word/0`)
    if let Some(w) = v.pointer("/ce/word/0") {
        let mut definitions = Vec::new();
        for row in items(&w["trs"]) {
            for tr in items(&row["tr"]) {
                let l = &tr["l"];
                let en: String = items(&l["i"])
                    .filter_map(|item| {
                        item.as_str()
                            .or_else(|| item.get("#text").and_then(Value::as_str))
                    })
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                let tran = l.get("#tran").and_then(Value::as_str).unwrap_or("").trim();
                if !en.is_empty() {
                    let meaning = if tran.is_empty() {
                        en
                    } else {
                        format!("{en}  ({tran})")
                    };
                    definitions.push((String::new(), meaning));
                }
            }
        }
        if !definitions.is_empty() {
            let head = w
                .pointer("/return-phrase/l/i")
                .and_then(Value::as_str)
                .unwrap_or(word);
            return Ok(DictEntry {
                source: "有道词典".into(),
                word: head.into(),
                uk_phone: None,
                us_phone: None,
                uk_speech_url: None,
                us_speech_url: None,
                definitions,
                examples,
                tags: Vec::new(),
                forms: Vec::new(),
            });
        }
    }

    Err(TranslateError::Invalid("Youdao dictionary"))
}

// ── 2. Cambridge English-Chinese Dictionary ─────────────────────────────────

const CAMBRIDGE_BASE: &str = "https://dictionary-api.eliaschen.dev";

pub struct CambridgeDictClient(Client);

impl CambridgeDictClient {
    pub fn new() -> Result<Self, TranslateError> {
        Ok(Self(
            crate::apply_proxy(
                Client::builder()
                    .timeout(Duration::from_secs(7))
                    .user_agent("Mozilla/5.0 (compatible; ScanoDictionary/1.0)"),
            )
            .build()?,
        ))
    }

    pub async fn lookup(&self, word: &str) -> Result<DictEntry, TranslateError> {
        let q = word.trim();
        let mut url = reqwest::Url::parse(&format!("{CAMBRIDGE_BASE}/api/dictionary/en-cn/"))
            .map_err(|_| TranslateError::Invalid("Cambridge"))?;
        url.path_segments_mut()
            .map_err(|_| TranslateError::Invalid("Cambridge"))?
            .pop_if_empty()
            .push(q);
        let resp = self
            .0
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await?;
        if resp.status().as_u16() == 404 {
            return Err(TranslateError::Message(format!("剑桥词典未找到词条：{q}")));
        }
        let v: Value = resp.error_for_status()?.json().await?;
        parse_cambridge(q, &v)
    }
}

fn clean_https(url: Option<&str>) -> Option<String> {
    let s = url?.trim();
    if s.starts_with("https://") {
        Some(s.to_owned())
    } else {
        None
    }
}

fn form_label(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "third-person singular" => "三单".into(),
        "past tense" => "过去式".into(),
        "past participle" => "过去分词".into(),
        "present participle" => "现在分词".into(),
        "plural" => "复数".into(),
        "comparative" => "比较级".into(),
        "superlative" => "最高级".into(),
        other => other.to_owned(),
    }
}

pub(super) fn parse_cambridge(word: &str, v: &Value) -> Result<DictEntry, TranslateError> {
    let headword = v
        .get("word")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(word)
        .to_owned();

    let mut uk_phone = None;
    let mut us_phone = None;
    let mut uk_speech_url = None;
    let mut us_speech_url = None;
    for p in items(&v["pronunciation"]) {
        let lang = p
            .get("lang")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let pron = p
            .get("pron")
            .and_then(Value::as_str)
            .map(|s| s.trim().trim_matches('/').to_owned())
            .filter(|s| !s.is_empty());
        let url = clean_https(p.get("url").and_then(Value::as_str));
        if lang == "uk" {
            uk_phone = uk_phone.or(pron);
            uk_speech_url = uk_speech_url.or(url);
        } else if lang == "us" {
            us_phone = us_phone.or(pron);
            us_speech_url = us_speech_url.or(url);
        }
    }

    let mut definitions = Vec::new();
    let mut examples = Vec::new();
    for def in items(&v["definition"]) {
        let pos = def
            .get("pos")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_owned();
        let trans = def
            .get("translation")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        let en_def = def.get("text").and_then(Value::as_str).unwrap_or("").trim();
        let combined = match (trans.is_empty(), en_def.is_empty()) {
            (false, false) => format!("{trans} ({en_def})"),
            (false, true) => trans.to_owned(),
            (true, false) => en_def.to_owned(),
            (true, true) => String::new(),
        };
        if !combined.is_empty() {
            definitions.push((pos, combined));
        }
        for ex in items(&def["example"]).take(2) {
            if examples.len() >= 4 {
                break;
            }
            let en = ex.get("text").and_then(Value::as_str).unwrap_or("").trim();
            let zh = ex
                .get("translation")
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim();
            if !en.is_empty() {
                examples.push((en.to_owned(), zh.to_owned()));
            }
        }
    }

    let mut forms = Vec::new();
    for item in items(&v["verbs"]) {
        let txt = item.get("text").and_then(Value::as_str).unwrap_or("").trim();
        let ty = item.get("type").and_then(Value::as_str).unwrap_or("").trim();
        if !txt.is_empty() && !ty.is_empty() && !ty.eq_ignore_ascii_case("plain form") {
            forms.push((form_label(ty), txt.to_owned()));
        }
    }

    if definitions.is_empty() && uk_phone.is_none() && us_phone.is_none() {
        return Err(TranslateError::Invalid("Cambridge dictionary"));
    }

    Ok(DictEntry {
        source: "剑桥词典".into(),
        word: headword,
        uk_phone,
        us_phone,
        uk_speech_url,
        us_speech_url,
        definitions,
        examples,
        tags: Vec::new(),
        forms,
    })
}

// ── 3. Offline ECDICT SQLite Dictionary (`stardict.db`) ─────────────────────

pub struct EcdictClient;

fn ecdict_tag_label(tag: &str) -> String {
    match tag.trim().to_ascii_lowercase().as_str() {
        "zk" => "中考".into(),
        "gk" => "高考".into(),
        "cet4" => "四级".into(),
        "cet6" => "六级".into(),
        "ky" => "考研".into(),
        "toefl" => "托福".into(),
        "ielts" => "雅思".into(),
        "gre" => "GRE".into(),
        other => other.to_ascii_uppercase(),
    }
}

fn ecdict_exchange_label(code: &str) -> Option<&'static str> {
    match code {
        "p" => Some("过去式"),
        "d" => Some("过去分词"),
        "i" => Some("现在分词"),
        "3" => Some("三单"),
        "r" => Some("比较级"),
        "t" => Some("最高级"),
        "s" => Some("复数"),
        "0" => Some("原形"),
        _ => None,
    }
}

impl EcdictClient {
    pub fn lookup(db_path: &Path, query: &str) -> Result<DictEntry, TranslateError> {
        let word = query.trim();
        if word.is_empty() {
            return Err(TranslateError::Message("查询词不能为空".into()));
        }
        if !db_path.is_file() {
            return Err(TranslateError::Unavailable(format!(
                "未找到离线词库 {}",
                db_path.display()
            )));
        }
        let conn = rusqlite::Connection::open_with_flags(
            db_path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .map_err(|e| TranslateError::Message(format!("打开 ECDICT 失败：{e}")))?;

        let sql = "SELECT word, phonetic, translation, tag, exchange FROM stardict WHERE word = ?1 LIMIT 1";
        let mut stmt = conn
            .prepare(sql)
            .map_err(|e| TranslateError::Message(format!("查询 ECDICT 失败：{e}")))?;

        let mut fetch = |w: &str| -> Option<(String, String, String, String, String)> {
            stmt.query_row([w], |row| {
                Ok((
                    row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(2)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                    row.get::<_, Option<String>>(4)?.unwrap_or_default(),
                ))
            })
            .ok()
        };

        let row = fetch(word)
            .or_else(|| {
                let lower = word.to_ascii_lowercase();
                (lower != word).then(|| fetch(&lower)).flatten()
            })
            .ok_or_else(|| TranslateError::Message(format!("ECDICT 未找到词条：{word}")))?;

        let (found_word, phonetic, translation, tag, exchange) = row;
        let mut definitions = Vec::new();
        for line in translation.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (pos, meaning) = line
                .split_once('.')
                .filter(|(p, _)| !p.is_empty() && p.len() < 8 && p.chars().all(|c| c.is_ascii_alphabetic()))
                .map_or((String::new(), line), |(p, m)| (format!("{p}."), m.trim()));
            if !meaning.is_empty() {
                definitions.push((pos, meaning.to_owned()));
            }
        }
        let tags: Vec<String> = tag
            .split_whitespace()
            .filter(|t| !t.is_empty())
            .map(ecdict_tag_label)
            .collect();
        let mut forms = Vec::new();
        for item in exchange.split('/') {
            if let Some((code, val)) = item.split_once(':')
                && let Some(label) = ecdict_exchange_label(code.trim())
            {
                let v = val.trim();
                if !v.is_empty() {
                    forms.push((label.to_owned(), v.to_owned()));
                }
            }
        }
        let phone = phonetic.trim().trim_matches('/').to_owned();
        Ok(DictEntry {
            source: "ECDICT 离线".into(),
            word: if found_word.is_empty() { word.to_owned() } else { found_word },
            uk_phone: (!phone.is_empty()).then_some(phone),
            us_phone: None,
            uk_speech_url: None,
            us_speech_url: None,
            definitions,
            examples: Vec::new(),
            tags,
            forms,
        })
    }
}

/// Unified dictionary lookup supporting Auto (Cambridge -> Youdao -> Offline ECDICT)
/// or an explicitly chosen dictionary source.
pub async fn lookup_dict(word: &str, source: DictSource) -> Result<DictEntry, TranslateError> {
    let q = word.trim().to_owned();
    match source {
        DictSource::Cambridge => CambridgeDictClient::new()?.lookup(&q).await,
        DictSource::Youdao => YoudaoDictClient::new()?.lookup(&q).await,
        DictSource::Ecdict => {
            let path = default_ecdict_path()
                .ok_or_else(|| TranslateError::Unavailable("缺少离线词库目录".into()))?;
            tokio::task::spawn_blocking(move || EcdictClient::lookup(&path, &q)).await?
        }
        DictSource::Auto => {
            let is_cjk = q.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c));
            if is_cjk {
                if let Ok(client) = YoudaoDictClient::new()
                    && let Ok(entry) = client.lookup(&q).await
                {
                    return Ok(entry);
                }
                return Err(TranslateError::Message(format!("未查到词条：{q}")));
            }
            // Race Youdao (fast in CN) and Cambridge in parallel so Auto never stalls
            // 7s waiting on an unreachable overseas endpoint.
            let q_yd = q.clone();
            let q_cb = q.clone();
            let yd_fut = async move {
                YoudaoDictClient::new()?.lookup(&q_yd).await
            };
            let cb_fut = async move {
                CambridgeDictClient::new()?.lookup(&q_cb).await
            };
            tokio::pin!(yd_fut);
            tokio::pin!(cb_fut);
            let first = tokio::select! {
                res = &mut yd_fut => match res {
                    Ok(entry) => return Ok(entry),
                    Err(_) => cb_fut.await,
                },
                res = &mut cb_fut => match res {
                    Ok(entry) => return Ok(entry),
                    Err(_) => yd_fut.await,
                },
            };
            if let Ok(entry) = first {
                return Ok(entry);
            }
            if let Some(path) = default_ecdict_path()
                && path.is_file()
            {
                return tokio::task::spawn_blocking(move || EcdictClient::lookup(&path, &q))
                    .await?;
            }
            Err(TranslateError::Message(format!("未查到词条：{q}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cambridge_and_ecdict() {
        let v = json!({
            "word": "apple",
            "pronunciation": [
                {"lang": "uk", "pron": "/ˈæp.əl/", "url": "https://dictionary.cambridge.org/uk.mp3"},
                {"lang": "us", "pron": "/ˈæp.əl/", "url": "https://dictionary.cambridge.org/us.mp3"}
            ],
            "definition": [{
                "pos": "noun",
                "text": "a round fruit",
                "translation": "苹果",
                "example": [{"text": "An apple a day", "translation": "一天一苹果"}]
            }],
            "verbs": [{"type": "plural", "text": "apples"}]
        });
        let entry = parse_cambridge("apple", &v).unwrap();
        assert_eq!(entry.source, "剑桥词典");
        assert_eq!(entry.uk_phone.as_deref(), Some("ˈæp.əl"));
        assert_eq!(entry.definitions[0].0, "noun");
        assert!(entry.definitions[0].1.contains("苹果"));
        assert_eq!(entry.examples[0].1, "一天一苹果");
        assert_eq!(entry.forms[0], ("复数".into(), "apples".into()));

        // Test offline ECDICT SQLite lookup with a temp DB file.
        let tmp = std::env::temp_dir().join(format!("scano-ecdict-{}.db", std::process::id()));
        let conn = rusqlite::Connection::open(&tmp).unwrap();
        conn.execute(
            "CREATE TABLE stardict (word TEXT, phonetic TEXT, translation TEXT, tag TEXT, exchange TEXT)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO stardict VALUES ('go', 'gəʊ', 'vi. 去，走\nn. 尝试', 'zk gk cet4', 'p:went/d:gone')",
            [],
        )
        .unwrap();
        drop(conn);

        let off = EcdictClient::lookup(&tmp, "Go").unwrap();
        let _ = std::fs::remove_file(&tmp);
        assert_eq!(off.source, "ECDICT 离线");
        assert_eq!(off.uk_phone.as_deref(), Some("gəʊ"));
        assert_eq!(off.definitions.len(), 2);
        assert_eq!(off.tags, vec!["中考", "高考", "四级"]);
        assert_eq!(off.forms[0], ("过去式".into(), "went".into()));
    }
}
