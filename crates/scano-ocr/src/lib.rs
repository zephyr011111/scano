#![forbid(unsafe_code)]
mod onnx_opt;
pub mod local;
pub use local::*;
pub mod worker;
pub use worker::{WorkerOcrClient, run_ocr_worker};
mod cloud;
pub use cloud::*;
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD};
use md5::{Digest, Md5};
use scano_core::{config::OcrProfile, model::{OcrLine, RectF}};
use serde::{Deserialize, Serialize};
use std::{sync::Arc, time::Duration};
use reqwest::multipart::{Form, Part};

#[derive(Debug,thiserror::Error)]
pub enum OcrError {

    #[error(transparent)]
    Http(
        #[from]
        reqwest::Error),

    #[error(transparent)]
    Decode(
        #[from]
        base64::DecodeError),

    #[error("OCR provider error: {0}")]
    Provider(String),

    #[error("Invalid bounding box")]
    Bounds,

    #[error("No enabled OCR engine")]
    Unavailable,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrRegionResult {
    pub bbox: RectF,
    pub source_text: String,
    pub translated_text: Option<String>,
    pub lines: Vec<OcrLine>,
    pub line_height: Option<f32>,
    #[serde(default)]
    pub layout_kind: Option<String>,
    #[serde(default)]
    pub layout_score: Option<f32>,
}
#[derive(Debug,Clone,Default)]
pub struct OcrOutput {
    pub lines: Vec<OcrLine>,
    pub regions: Vec<OcrRegionResult>,
    pub rendered_jpeg: Option<Vec<u8>>,
    pub detected_lang: Option<String>,
    pub provider_id: String,
}
#[async_trait]
pub trait OcrEngine: Send + Sync {
    async fn recognize(&self, png: &[u8], from: &str, to: &str)
    -> Result<OcrOutput, OcrError>;
}

#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Reply {
    error_code: String,
    lan_from: Option<String>,
    image: Option<String>,
    res_regions: Option<Vec<Region>>,
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Region {
    bounding_box: String,
    context: String,
    tran_content: Option<String>,
    lineheight: Option<f32>,
    #[serde(default)]
    lines: Vec<Line>,
}
#[derive(Deserialize)]
#[serde(rename_all="camelCase")]
struct Line {
    bounding_box: String,
    text: String,
}

fn bounds(s: &str) -> Result<RectF, OcrError> {
    if s.split(',').count() == 8 {
        let coords = s.split(',').map(|v| v.trim().parse::<f32>().map_err(|_| OcrError::Bounds))
            .collect::<Result<Vec<_>, _>>()?;
        return cloud::polygon(coords.chunks_exact(2).map(|p| (p[0], p[1])));
    }
    let mut parts = s.split(',');
    let mut next =
        ||
            parts.next().and_then(|s|
                            s.trim().parse::<f32>().ok()).filter(|n|
                        n.is_finite()).ok_or(OcrError::Bounds);
    let rect = RectF { x: next()?, y: next()?, w: next()?, h: next()? };
    if parts.next().is_some() || rect.w < 0. || rect.h < 0. {
        return Err(OcrError::Bounds)
    }
    Ok(rect)
}
impl Reply {
    fn output(self) -> Result<OcrOutput, OcrError> {
        if self.error_code != "0" {
            return Err(OcrError::Provider(self.error_code))
        }
        let mut out =
            OcrOutput {
                provider_id: "youdao".into(),
                detected_lang: self.lan_from,
                rendered_jpeg: self.image.filter(|s|
                                    !s.is_empty()).map(|s| STANDARD.decode(s)).transpose()?,
                ..Default::default()
            };
        for r in
            self.res_regions.ok_or_else(||
                        OcrError::Provider("missing resRegions".into()))? {
            let bbox = bounds(&r.bounding_box)?;
            let mut lines = Vec::new();
            for l in r.lines {
                lines.push(OcrLine {
                        bbox: bounds(&l.bounding_box)?,
                        text: l.text,
                        confidence: 1.,
                    });
            }
            if lines.is_empty() && !r.context.is_empty() {
                lines.push(OcrLine {
                        bbox,
                        text: r.context.clone(),
                        confidence: 1.,
                    });
            }
            out.lines.extend_from_slice(&lines);
            out.regions.push(OcrRegionResult {
                    bbox,
                    source_text: r.context,
                    translated_text: r.tran_content,
                    lines,
                    line_height: r.lineheight,
                    layout_kind: None,
                    layout_score: None,
                });
        }
        Ok(out)
    }
}

const CLIENTELE: &str = "deskdict";
fn sign(encoded: &str, salt: &str, secret: &str) -> String {
    let n = encoded.len();
    let raw =
        format!("{CLIENTELE}{}{n}{}{salt}{secret}",&encoded[..10.min(n)],&encoded[n.saturating_sub(10)..]);
    format!("{:x}",Md5::digest(raw.as_bytes()))
}
pub struct YoudaoFreeOcrClient {
    http: reqwest::Client,
    secret: String,
}
pub(crate) fn apply_proxy(builder: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    let cfg = scano_core::config::runtime_proxy();
    match cfg.mode {
        scano_core::config::ProxyMode::Direct => builder.no_proxy(),
        scano_core::config::ProxyMode::Custom => {
            if !cfg.custom_proxy.is_empty()
                && let Ok(proxy) = reqwest::Proxy::all(&cfg.custom_proxy)
            {
                builder.no_proxy().proxy(proxy)
            } else {
                builder.no_proxy()
            }
        }
        scano_core::config::ProxyMode::System => {
            if let Some(url) = scano_core::config::detect_desktop_system_proxy()
                && let Ok(proxy) = reqwest::Proxy::all(&url)
            {
                return builder.proxy(proxy);
            }
            builder
        }
    }
}

impl YoudaoFreeOcrClient {
    pub fn new(secret: String) -> Result<Self, OcrError> {
        Ok(Self {
                http: apply_proxy(reqwest::Client::builder().timeout(Duration::from_secs(30))).build()?,
                secret,
            })
    }
}
#[async_trait]
impl OcrEngine for YoudaoFreeOcrClient {
    async fn recognize(&self, png: &[u8], from: &str, to: &str)
        -> Result<OcrOutput, OcrError> {
        let salt =
            format!("0.{:018}",uuid::Uuid::new_v4().as_u128()%1_000_000_000_000_000_000);
        let signature = sign(&STANDARD.encode(png), &salt, &self.secret);
        let (file_name, mime) = if png.starts_with(&[0xFF, 0xD8, 0xFF]) {
            ("capture.jpg", "image/jpeg")
        } else {
            ("capture.png", "image/png")
        };
        let file = Part::bytes(png.to_vec()).file_name(file_name).mime_str(mime)?;
        let form = Form::new()
            .part("multipartFile", file)
            .text("clientele", CLIENTELE)
            .text("salt", salt)
            .text("sign", signature)
            .text("from", from.to_owned())
            .text("to", to.to_owned())
            .text("isSaveHistory", "true")
            .text("isSyncSaveHistory", "true")
            .text("funDesc", "photo_translate");
        self.http.post("https://ocrtran.youdao.com/ocr/imgtranocr")
            .multipart(form).send().await?.error_for_status()?
            .json::<Reply>().await?.output()
    }
}

/// Register enabled profiles in configuration order.
#[derive(Default)]
pub struct OcrRouter(Vec<(OcrProfile, Arc<dyn OcrEngine>)>);
impl OcrRouter {
    pub fn register(&mut self, profile: OcrProfile,
        engine: Arc<dyn OcrEngine>) {
        self.0.push((profile, engine))
    }
}
#[async_trait]
impl OcrEngine for OcrRouter {
    async fn recognize(&self, png: &[u8], from: &str, to: &str)
        -> Result<OcrOutput, OcrError> {
        let mut last = OcrError::Unavailable;
        for (profile, engine) in &self.0 {
            match engine.recognize(png, from, to).await {
                Ok(mut result) => {
                    result.provider_id = profile.id.clone();
                    return Ok(result)
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn signature() {
        assert_eq!(sign("abcdefghijklmnopqrstuvwx","0.5","test"),"724e0636f3be70b6f78b5ee3f4576a49");
    }
    fn parse(s: &str) -> OcrOutput {
        serde_json::from_str::<Reply>(s).unwrap().output().unwrap()
    }
    #[test]
    fn multiline() {
        let o =
            parse(r#"{"errorCode":"0","lanFrom":"en","image":"/9g=","resRegions":[{"boundingBox":"1,2,30,40","context":"a b","tranContent":"甲乙","lineheight":20,"lines":[{"boundingBox":"1,2,30,20","text":"a"},{"boundingBox":"1,22,30,20","text":"b"}]}]}"#);
        assert_eq!(o.lines[1].bbox.y,22.);
        assert_eq!(o.regions[0].line_height,Some(20.));
        assert_eq!(o.rendered_jpeg,Some(vec![255,216]));
    }
    #[test]
    fn blank() {
        let o = parse(r#"{"errorCode":"0","resRegions":[]}"#);
        assert!(o.lines.is_empty()&&o.rendered_jpeg.is_none());
    }
    struct Mock(bool);
    #[async_trait]
    impl OcrEngine for Mock {
        async fn recognize(&self, _: &[u8], _: &str, _: &str)
            -> Result<OcrOutput, OcrError> {
            self.0.then(OcrOutput::default).ok_or(OcrError::Bounds)
        }
    }
    #[tokio::test]
    async fn fallback() {
        let mut router = OcrRouter::default();
        for (id, ok) in [("a", false), ("b", true)] {
            router.register(OcrProfile::new(id,
                    scano_core::config::OcrProviderKind::YoudaoFree),
                Arc::new(Mock(ok)));
        }
        assert_eq!(router.recognize(&[],"auto","en").await.unwrap().provider_id,"b");
    }
}
