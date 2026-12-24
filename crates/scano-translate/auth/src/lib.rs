#![forbid(unsafe_code)]
use hmac::{Hmac, Mac};
use sha2::{Sha256, Digest};
use time::OffsetDateTime;
use std::fmt::Write as _;
use std::time::Instant;
use reqwest::{Client, ClientBuilder, RequestBuilder};
use serde_json::Value;
use tokio::sync::Mutex;

pub fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

pub fn apply_proxy(builder: ClientBuilder) -> ClientBuilder {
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

fn hash(s: &str) -> String { hex_encode(Sha256::digest(s)) }
pub fn v3(id: &str, key: &str, q: &str, salt: &str, t: &str) -> String {
    let n = q.chars().count();
    let input =
        if n <= 20 {
            q.to_owned()
        } else {
            format!("{}{n}{}",q.chars().take(10).collect::<String>(),q.chars().skip(n-10).collect::<String>())
        };
    hash(&format!("{id}{input}{salt}{t}{key}"))
}
pub fn youdao(id: &str, key: &str, q: &str) -> Vec<(&'static str, String)> {
    let salt = uuid::Uuid::new_v4().to_string();
    let t = OffsetDateTime::now_utc().unix_timestamp().to_string();
    let sign = v3(id, key, q, &salt, &t);
    vec![("appKey",id.into()),("salt",salt),("curtime",t),("signType","v3".into()),("sign",sign)]
}
fn mac(key: &[u8], s: &str) -> Vec<u8> {
    let mut h =
        Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    h.update(s.as_bytes());
    h.finalize().into_bytes().to_vec()
}
const MIME: &str = "application/json; charset=utf-8";
pub fn tc3(key: &str, service: &str, body: &str, now: OffsetDateTime)
    -> String {
    let date = now.date().to_string();
    let ts = now.unix_timestamp();
    let canonical =
        format!("POST\n/\n\ncontent-type:{MIME}\nhost:{service}.tencentcloudapi.com\n\ncontent-type;host\n{}",hash(body));
    let input =
        format!("TC3-HMAC-SHA256\n{ts}\n{date}/{service}/tc3_request\n{}",hash(&canonical));
    let dated = mac(format!("TC3{key}").as_bytes(), &date);
    let signing = mac(&mac(&dated, service), "tc3_request");
    hex_encode(mac(&signing, &input))
}
pub fn tencent(http: &Client, id: &str, key: &str, service: &str,
    action: &str, version: &str, payload: Value) -> RequestBuilder {
    let now = OffsetDateTime::now_utc();
    let body = payload.to_string();
    let sig = tc3(key, service, &body, now);
    let auth =
        format!("TC3-HMAC-SHA256 Credential={id}/{}/{service}/tc3_request, SignedHeaders=content-type;host, Signature={sig}",now.date());
    http.post(format!("https://{service}.tencentcloudapi.com/")).header("Content-Type",
                                MIME).header("X-TC-Action",
                            action).header("X-TC-Version",
                        version).header("X-TC-Region",
                    "ap-guangzhou").header("X-TC-Timestamp",
                now.unix_timestamp().to_string()).header("Authorization",
            auth).body(body)
}
#[derive(Default)]
pub struct TokenCache(Mutex<Option<(Instant, u64, String)>>);
impl TokenCache {
    pub async fn token(&self, http: &Client, id: &str, key: &str)
        -> reqwest::Result<Option<String>> {
        // Serialize refreshes so concurrent calls share one grant.
        let mut cache = self.0.lock().await;
        if let Some((start, ttl, token)) = &*cache {
            if start.elapsed().as_secs() < *ttl {
                return Ok(Some(token.clone()))
            }
        }
        let start = Instant::now();
        let v =
            send(http.post("https://aip.baidubce.com/oauth/2.0/token").query(&[("grant_type",
                                            "client_credentials"), ("client_id", id),
                                        ("client_secret", key)])).await?;
        let Some(token) =
            v["access_token"].as_str().filter(|s|
                    !s.is_empty()) else { return Ok(None) };
        let ttl = v["expires_in"].as_u64().unwrap_or(0);
        *cache = Some((start, ttl - 60.min(ttl / 10), token.into()));
        Ok(Some(token.into()))
    }
}
pub async fn send(req: RequestBuilder) -> reqwest::Result<Value> {
    async {
                req.send().await?.error_for_status()?.json().await
            }.await.map_err(reqwest::Error::without_url)
}
