use super::*;
use scano_core::config::TranslateProviderKind;
use tokio::sync::Barrier;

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
