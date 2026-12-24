use super::*;
use scano_cloud_auth as auth;
use serde_json::{json, Value};
use reqwest::Client;

type Output = Result<OcrOutput, OcrError>;

pub(super) fn polygon(points: impl Iterator<Item = (f32, f32)>)
    -> Result<RectF, OcrError> {
    let (mut x, mut y) = (f32::INFINITY, f32::INFINITY);
    let (mut right, mut bottom) = (f32::NEG_INFINITY, f32::NEG_INFINITY);
    let mut count = 0;
    for (a, b) in points {
        if !a.is_finite() || !b.is_finite() { return Err(OcrError::Bounds) }
        x = x.min(a);
        y = y.min(b);
        right = right.max(a);
        bottom = bottom.max(b);
        count += 1;
    }
    if count != 4 { return Err(OcrError::Bounds) }
    Ok(RectF { x, y, w: right - x, h: bottom - y })
}

fn decode<T: serde::de::DeserializeOwned>(v: Value) -> Result<T, OcrError> {
    serde_json::from_value(v).map_err(|e| OcrError::Provider(e.to_string()))
}

fn youdao(mut v: Value) -> Output {
    if v["errorCode"] != "0" && v["errorCode"] != 0 {
        return Err(OcrError::Provider(v["errorCode"].to_string()))
    }
    v["errorCode"] = json!("0");
    if let Some(regions) = v["Result"]["regions"].as_array_mut() {
        // Normalize OCR-only regions to the image translation reply schema.
        for r in regions.iter_mut() {
            let lines = r["lines"].as_array().ok_or(OcrError::Bounds)?;
            let text =
                lines.iter().filter_map(|l|
                                l["text"].as_str()).collect::<Vec<_>>().join("\n");
            if r["boundingBox"].is_null() {
                let boxes =
                    lines.iter().map(|l|
                                    bounds(l["boundingBox"].as_str().ok_or(OcrError::Bounds)?)).collect::<Result<Vec<_>,
                            OcrError>>()?;
                let first = boxes.first().ok_or(OcrError::Bounds)?;
                let (mut x, mut y, mut right, mut bottom) =
                    (first.x, first.y, first.x + first.w, first.y + first.h);
                for b in boxes {
                    x = x.min(b.x);
                    y = y.min(b.y);
                    right = right.max(b.x + b.w);
                    bottom = bottom.max(b.y + b.h);
                }
                r["boundingBox"] =
                    json!(format!("{x},{y},{},{}",right-x,bottom-y));
            }
            r["context"] = json!(text);
        }
        v["resRegions"] = Value::Array(std::mem::take(regions));
    }
    let mut out = decode::<Reply>(v)?.output()?;
    out.provider_id = "youdao-cloud".into();
    Ok(out)
}

#[derive(Deserialize)]
struct Location {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}
#[derive(Deserialize)]
struct Word {
    words: String,
    location: Location,
}
fn baidu(v: Value) -> Output {
    let mut out =
        OcrOutput { provider_id: "baidu".into(), ..Default::default() };
    for word in decode::<Vec<Word>>(v["words_result"].clone())? {
        let b = word.location;
        if b.width < 0. || b.height < 0. { return Err(OcrError::Bounds) }
        out.lines.push(OcrLine {
                text: word.words,
                bbox: RectF { x: b.left, y: b.top, w: b.width, h: b.height },
                confidence: 1.,
            });
    }
    Ok(out)
}

#[derive(Deserialize)]
#[serde(rename_all="PascalCase")]
struct Point {
    x: f32,
    y: f32,
}
#[derive(Deserialize)]
#[serde(rename_all="PascalCase")]
struct Detection {
    detected_text: String,
    polygon: Vec<Point>,
    confidence: Option<f32>,
}
fn tencent(v: Value) -> Output {
    let mut out =
        OcrOutput { provider_id: "tencent".into(), ..Default::default() };
    for d in
        decode::<Vec<Detection>>(v["Response"]["TextDetections"].clone())? {
        out.lines.push(OcrLine {
                text: d.detected_text,
                bbox: polygon(d.polygon.iter().map(|p| (p.x, p.y)))?,
                confidence: d.confidence.unwrap_or(100.) / 100.,
            });
    }
    Ok(out)
}

fn http() -> Result<Client, OcrError> {
    Ok(crate::apply_proxy(Client::builder().timeout(Duration::from_secs(30))).build()?)
}
pub struct YoudaoCloudOcrClient {
    http: Client,
    id: String,
    key: String,
    translate: bool,
}
impl YoudaoCloudOcrClient {
    pub fn new(id: String, key: String) -> Result<Self, OcrError> {
        Ok(Self { http: http()?, id, key, translate: false })
    }
    /// Enable the separately billed image translation API.
    pub fn with_image_translation(mut self, enabled: bool) -> Self {
        self.translate = enabled;
        self
    }
}
#[async_trait]
impl OcrEngine for YoudaoCloudOcrClient {
    async fn recognize(&self, png: &[u8], from: &str, to: &str) -> Output {
        let q = STANDARD.encode(png);
        let mut form = auth::youdao(&self.id, &self.key, &q);
        let url =
            if self.translate {
                form.extend([("q", q), ("from", from.into()),
                            ("to", to.into()), ("render", "1".into())]);
                "https://openapi.youdao.com/ocrtransapi/v2"
            } else {
                form.extend([("img", q), ("langType", from.into()),
                            ("detectType", "10012".into()), ("imageType", "1".into()),
                            ("docType", "json".into())]);
                "https://openapi.youdao.com/ocrapi"
            };
        youdao(auth::send(self.http.post(url).form(&form)).await?)
    }
}
pub struct BaiduOcrClient {
    http: Client,
    id: String,
    key: String,
    cache: auth::TokenCache,
}
impl BaiduOcrClient {
    pub fn new(id: String, key: String) -> Result<Self, OcrError> {
        Ok(Self { http: http()?, id, key, cache: Default::default() })
    }
}
#[async_trait]
impl OcrEngine for BaiduOcrClient {
    async fn recognize(&self, png: &[u8], from: &str, _: &str) -> Output {
        let token =
            self.cache.token(&self.http, &self.id,
                                &self.key).await?.ok_or_else(||
                        OcrError::Provider("Baidu OAuth".into()))?;
        let lang =
            match from {
                "en" => "ENG",
                "ja" => "JAP",
                "ko" => "KOR",
                "fr" => "FRE",
                "de" => "GER",
                "es" => "SPA",
                "ru" => "RUS",
                _ => "CHN_ENG",
            };
        let req =
            self.http.post("https://aip.baidubce.com/rest/2.0/ocr/v1/general").query(&[("access_token",
                                    token)]).form(&[("image", STANDARD.encode(png)),
                            ("language_type", lang.into()),
                            ("detect_direction", "true".into())]);
        baidu(auth::send(req).await?)
    }
}
pub struct TencentOcrClient {
    http: Client,
    id: String,
    key: String,
}
impl TencentOcrClient {
    pub fn new(id: String, key: String) -> Result<Self, OcrError> {
        Ok(Self { http: http()?, id, key })
    }
}
#[async_trait]
impl OcrEngine for TencentOcrClient {
    async fn recognize(&self, png: &[u8], from: &str, _: &str) -> Output {
        let lang =
            match from {
                "en" => "eng",
                "ja" => "jap",
                "ko" => "kor",
                "zh" | "zh-CHS" => "zh",
                _ => "auto",
            };
        let req =
            auth::tencent(&self.http, &self.id, &self.key, "ocr",
                "GeneralBasicOCR", "2018-11-19",
                json!({"ImageBase64":STANDARD.encode(png),"LanguageType":lang}));
        tencent(auth::send(req).await?)
    }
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
        assert_eq!(auth::tc3("key","ocr","{}",time::OffsetDateTime::UNIX_EPOCH),"941391d4c2987b3e26463666055de482ad519b9d2647ff77bb36e0c7effc8655");
    }
    #[test]
    fn youdao_lines() {
        let out =
            youdao(json!({"errorCode":"0","Result":{"regions":[{"lines":[{"text":"a","boundingBox":"2,1,10,2,9,5,1,4"}]}]}})).unwrap();
        assert_eq!(out.regions[0].source_text,"a");
        assert_eq!(out.lines[0].bbox.w,9.);
    }
    #[test]
    fn image_translation() {
        let out =
            youdao(json!({"errorCode":"0","resRegions":[{"context":"a","tranContent":"甲","boundingBox":"1,2,3,4"}]})).unwrap();
        assert_eq!(out.regions[0].translated_text.as_deref(),Some("甲"));
    }
    #[test]
    fn baidu_words() {
        let out =
            baidu(json!({"words_result":[{"words":"a","location":{"left":2,"top":3,"width":4,"height":5}}]})).unwrap();
        let b = out.lines[0].bbox;
        assert_eq!((b.x,b.y,b.w,b.h),(2.,3.,4.,5.));
    }
    #[test]
    fn tencent_polygon() {
        let out =
            tencent(json!({"Response":{"TextDetections":[{"DetectedText":"a","Confidence":90,"Polygon":[{"X":3,"Y":1},{"X":9,"Y":2},{"X":8,"Y":5},{"X":1,"Y":4}]}]}})).unwrap();
        let b = out.lines[0].bbox;
        assert_eq!((b.x,b.y,b.w,b.h),(1.,1.,8.,4.));
        assert_eq!(out.lines[0].confidence,0.9);
    }
}
