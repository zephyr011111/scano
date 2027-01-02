use super::*;
use scano_core::config::TranslateProviderKind;
use tokio::sync::Barrier;

fn make_google_rpc_reply(inner: Value) -> String {
    let payload = json!([["wrb.fr", GOOGLE_RPC_ID, inner.to_string(), null, null, null, "generic"]]);
    format!(")]}}'\n\n123\n{payload}\n")
}

#[test]
fn google_rpc_segments_and_scripts() {
    // English punctuation, apostrophe, and compound hyphen joining.
    let en = make_google_rpc_reply(json!([
        [null, null, "fr"],
        [[[[null], null, null, null, null, [
            ["Hello"], [","], ["world."], ["l’"], ["économie"], ["E-"], ["Mail"]
        ]]]]
    ]));
    assert_eq!(
        google_rpc_result(&en, "en").unwrap(),
        ("Hello, world. l’économie E-Mail".into(), Some("fr".into()))
    );

    // Chinese target: no spaces between CJK, keep space between adjacent ASCII words.
    let zh = make_google_rpc_reply(json!([
        [null, null, "en"],
        [[[[null], null, null, null, null, [
            ["打开"], ["Visual"], ["Studio"], ["编辑器"]
        ]]]]
    ]));
    assert_eq!(
        google_rpc_result(&zh, "zh-CN").unwrap(),
        ("打开Visual Studio编辑器".into(), Some("en".into()))
    );

    // Thai / Lao / Khmer / Myanmar targets: no forced spaces between segments.
    for target in ["th", "lo", "km", "my"] {
        let raw = make_google_rpc_reply(json!([
            [null, null, "en"],
            [[[[null], null, null, null, null, [
                ["สวัสดี"], ["ทุกคน"]
            ]]]]
        ]));
        assert_eq!(
            google_rpc_result(&raw, target).unwrap(),
            ("สวัสดีทุกคน".into(), Some("en".into()))
        );
    }

    // Fallback to result[0] when result[5] is absent.
    let simple = make_google_rpc_reply(json!([
        [null, null, "ja"],
        [[["你好世界"]]]
    ]));
    assert_eq!(
        google_rpc_result(&simple, "zh-CN").unwrap(),
        ("你好世界".into(), Some("ja".into()))
    );

    // Empty / invalid RPC payloads fail.
    assert!(google_rpc_result("not-json", "en").is_err());
    let empty = make_google_rpc_reply(json!([[null, null, "en"], [[["   "]]]]));
    assert!(google_rpc_result(&empty, "en").is_err());
}

#[test]
fn google_segments() {
    let v = json!([[["一","one"],["二","two"]],null,"en"]);
    assert_eq!(google_result(&v).unwrap(),("一二".into(),Some("en".into())));
}

#[test]
fn bing_response() {
    let v = json!([{"translations":[{"text":"你好"}],"detectedLanguage":{"language":"en"}}]);
    assert_eq!(bing::parse(&v).unwrap(),("你好".into(),Some("en".into())));
}

#[test]
fn language_codes() {
    assert_eq!(bing::lang("auto"),"auto-detect");
    assert_eq!(bing::lang("zh-CHS"),"zh-Hans");
    assert_eq!(bing::lang("zh-CN"),"zh-Hans");
    assert_eq!(google_lang("zh-CHS"),"zh-CN");
    assert_eq!(bing::lang("ja"),"ja");
}

#[test]
fn openai_response() {
    let v = json!({"choices":[{"message":{"content":r#"["甲","乙"]"#}}]});
    let raw = content(&v).unwrap();
    assert_eq!(array(raw,2).unwrap(),vec!["甲","乙"]);
    assert!(array(raw,3).is_none());
    assert!(array("bad",1).is_none());

    // Markdown fence with leading/trailing whitespace must still parse.
    let fenced = "\n  ```json\n  [\"甲\", \"乙\"]\n  ```\n";
    assert_eq!(array(fenced, 2).unwrap(), vec!["甲", "乙"]);
    let plain_fenced = "  ```\n[\"a\"]\n```  ";
    assert_eq!(array(plain_fenced, 1).unwrap(), vec!["a"]);

    // Truncated response (finish_reason == "length") must error.
    let truncated = json!({"choices":[{"finish_reason":"length","message":{"content":"半句"}}]});
    assert!(content(&truncated).is_err());
}

#[test]
fn llm_prompt_language_names() {
    assert_eq!(llm_lang_name("auto"), "the automatically detected source language");
    assert_eq!(llm_lang_name("zh-CHS"), "Simplified Chinese");
    assert_eq!(llm_lang_name("zh-CHT"), "Traditional Chinese (Taiwan)");
    assert_eq!(llm_lang_name("zh-HK"), "Traditional Chinese (Hong Kong)");
    assert_eq!(llm_lang_name("ja"), "Japanese");

    let p_both = render_llm_prompt(DEFAULT_LLM_PROMPT, "auto", "zh-CHT");
    assert!(p_both.contains("the automatically detected source language"), "{p_both}");
    assert!(p_both.contains("Traditional Chinese (Taiwan)"), "{p_both}");
    assert!(!p_both.contains("zh-CHT"), "{p_both}");

    let p_only_from = render_llm_prompt("Translate from {from}.", "en", "ja");
    assert!(p_only_from.contains("English"), "{p_only_from}");
    assert!(p_only_from.contains("Japanese"), "{p_only_from}");

    let p_none = render_llm_prompt("Be concise.", "en", "zh-HK");
    assert!(p_none.contains("English") && p_none.contains("Traditional Chinese (Hong Kong)"), "{p_none}");
}

#[tokio::test]
async fn translate_concurrent_detected_lang_is_deterministic() {
    let inputs = vec!["first".to_owned(), "second".to_owned()];
    let (res, detected) = translate_concurrent(&inputs, |text| async move {
        if text == "first" {
            tokio::time::sleep(Duration::from_millis(30)).await;
            Ok(("1".to_owned(), Some("ja".to_owned())))
        } else {
            Ok(("2".to_owned(), Some("fr".to_owned())))
        }
    })
    .await
    .unwrap();
    assert_eq!(res, vec!["1", "2"]);
    assert_eq!(detected.as_deref(), Some("ja"));
}

#[test]
fn dictionary() {
    let v = json!({
        "ec":{"word":[{"ukphone":"æpl","usspeech":"apple&type=2",
            "trs":[{"tr":[{"l":{"i":["n. 苹果"]}}]}]}]},
        "blng_sents_part":{"sentence-pair":[{"sentence":"An apple","sentence-translation":"一个苹果"}]}
    });
    let entry = dict::parse("apple",&v).unwrap();
    assert_eq!(entry.uk_phone.as_deref(),Some("æpl"));
    assert_eq!(entry.us_speech_url.unwrap(),"https://dict.youdao.com/dictvoice?audio=apple&type=2");
    assert_eq!(entry.definitions[0],("n.".into(),"苹果".into()));
    assert_eq!(entry.examples[0].1,"一个苹果");
}

struct Mock {
    ok: bool,
    barrier: Arc<Barrier>,
}

#[async_trait]
impl Translator for Mock {
    async fn translate(&self,r: &TranslateRequest) -> Response {
        self.barrier.wait().await;
        if !self.ok { return Err(TranslateError::Invalid("mock")); }
        Ok(TranslateResponse { translations:r.texts.clone(), ..Default::default() })
    }
}

fn fixture(parties: usize) -> (TranslateRouter,TranslateRequest) {
    let barrier = Arc::new(Barrier::new(parties));
    let mut router = TranslateRouter::default();
    for (id,ok) in [("first",false),("second",true)] {
        router.register(TranslateProfile::new(id,TranslateProviderKind::GoogleFree),
            Arc::new(Mock { ok, barrier:barrier.clone() }));
    }
    (router,TranslateRequest { texts:vec!["test".into()],from:"auto".into(),to:"zh-CN".into() })
}

#[tokio::test]
async fn fallback() {
    let (router,r) = fixture(1);
    assert_eq!(router.translate_with_fallback(&r).await.unwrap().provider_id,"second");
}

#[tokio::test]
async fn parallel() {
    let (router,r) = fixture(2);
    let ids = ["second".into(),"first".into(),"missing".into()];
    let results = tokio::time::timeout(Duration::from_secs(2),
        router.translate_parallel(&r,&ids)).await.unwrap();
    assert_eq!(results[0].as_ref().unwrap().provider_id,"second");
    assert!(results[1].is_err() && results[2].is_err());
}

struct DelayedMock {
    delay: Duration,
    prefix: &'static str,
}

#[async_trait]
impl Translator for DelayedMock {
    async fn translate(&self, r: &TranslateRequest) -> Response {
        tokio::time::sleep(self.delay).await;
        Ok(TranslateResponse {
            translations: r.texts.iter().map(|t| format!("{}:{t}", self.prefix)).collect(),
            ..Default::default()
        })
    }
}

#[tokio::test]
async fn translate_race() {
    let mut router = TranslateRouter::default();
    router.register(
        TranslateProfile::new("slow", TranslateProviderKind::GoogleFree),
        Arc::new(DelayedMock { delay: Duration::from_secs(5), prefix: "slow" }),
    );
    router.register(
        TranslateProfile::new("fast", TranslateProviderKind::BingFree),
        Arc::new(DelayedMock { delay: Duration::from_millis(5), prefix: "fast" }),
    );
    let req = TranslateRequest {
        texts: vec!["hello".into()],
        from: "auto".into(),
        to: "zh-CN".into(),
    };
    let started = std::time::Instant::now();
    let res = router.translate_race(&req).await.unwrap();
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(200), "elapsed {elapsed:?}");
    assert_eq!(res.provider_id, "fast");
    assert_eq!(res.translations, vec!["fast:hello"]);
}
