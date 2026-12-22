//! Direct Microsoft Edge Read Aloud neural TTS (ported from `Pylogmon/manggo-plugin-microsoft-tts`).
//!
//! Connects directly to Microsoft Edge's WebSocket TTS endpoints using the
//! `Sec-MS-GEC` v2 token algorithm — no API key and no third-party relay required.

use super::TranslateError;
use futures_util::{SinkExt, StreamExt};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use time::OffsetDateTime;
use tokio_tungstenite::tungstenite::{
    Message,
    client::IntoClientRequest,
    http::HeaderValue,
};

const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const EDGE_MAJOR: &str = "155";
const SEC_MS_GEC_VERSION: &str = "2-155.0.4283.45";
const GEC_PREFIX: &str = "Copyright (C) Microsoft Corporation. All rights reserved.";
const WINDOWS_EPOCH_SECS: u64 = 11_644_473_600;
const DEFAULT_OUTPUT_FORMAT: &str = "audio-24khz-48kbitrate-mono-mp3";
const MAX_CHUNK_BYTES: usize = 3800;

struct Endpoint {
    url: &'static str,
    token_param: &'static str,
}

const EDGE_ENDPOINT: Endpoint = Endpoint {
    url: "wss://api.msedgeservices.com/tts/cognitiveservices/websocket/v1",
    token_param: "Ocp-Apim-Subscription-Key",
};

const BING_ENDPOINT: Endpoint = Endpoint {
    url: "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1",
    token_param: "TrustedClientToken",
};

fn swap_and_mul(word: u32, factor: u32) -> u32 {
    word.rotate_left(16).wrapping_mul(factor)
}

fn cs64_hex(input: &[u8], digest: &[u8]) -> String {
    let padded_len = input.len().div_ceil(8) * 8;
    let mut padded = vec![0u8; padded_len];
    padded[..input.len()].copy_from_slice(input);

    let even_key = u32::from_le_bytes(digest[0..4].try_into().unwrap()) | 1;
    let odd_key = u32::from_le_bytes(digest[4..8].try_into().unwrap()) | 1;
    let mut state: u32 = 0;
    let mut state_sum: u32 = 0;
    let mut swap_sum: u32 = 0;
    let mut last_swap: u32 = 0;

    for chunk in padded.chunks_exact(8) {
        let even = u32::from_le_bytes(chunk[0..4].try_into().unwrap());
        let odd = u32::from_le_bytes(chunk[4..8].try_into().unwrap());
        let even_term = even.wrapping_mul(even_key);
        let odd_term = odd.wrapping_mul(odd_key);

        let left_swap = swap_and_mul(
            swap_and_mul(even, 0xef05_69fb).wrapping_add(even_term),
            0x76f5_0f34,
        );
        let right_swap = swap_and_mul(
            swap_and_mul(odd, 0xc317_13db).wrapping_add(odd_term),
            0x1881_ce3c,
        );
        last_swap = swap_and_mul(right_swap, 0x35bd_1ec9).wrapping_add(right_swap);
        swap_sum = swap_sum
            .wrapping_add(swap_and_mul(left_swap, 0xc3ef_ea97))
            .wrapping_add(left_swap)
            .wrapping_add(last_swap);

        let mut left = state.wrapping_mul(even_key).wrapping_add(even_term);
        for factor in [0xcf98_b111u32, 0x8708_5b9f, 0x12ce_b96d, 0x257e_1d83] {
            left = swap_and_mul(left, factor);
        }
        state = left.wrapping_mul(odd_key).wrapping_add(odd_term);
        for factor in [0xa274_16f5u32, 0xd383_96ff, 0x7c93_2b89, 0xbfa4_9f69] {
            state = swap_and_mul(state, factor);
        }
        state_sum = state_sum.wrapping_add(left).wrapping_add(state);
    }

    let mut out = String::with_capacity(16);
    for b in (last_swap ^ state)
        .to_le_bytes()
        .into_iter()
        .chain((swap_sum ^ state_sum).to_le_bytes())
    {
        let _ = write!(out, "{b:02x}");
    }
    out
}

fn sec_ms_gec(unix_secs: u64) -> String {
    let win_secs = WINDOWS_EPOCH_SECS + unix_secs;
    let ticks = (win_secs / 300) * 300 * 10_000_000;
    let payload = format!("{GEC_PREFIX}{ticks}{TRUSTED_CLIENT_TOKEN}");
    let digest = Sha256::digest(payload.as_bytes());
    let mut sha_hex = String::with_capacity(64);
    for b in digest {
        let _ = write!(sha_hex, "{b:02x}");
    }
    format!("{}-{sha_hex}", cs64_hex(payload.as_bytes(), &digest)).to_ascii_uppercase()
}

fn resolve_voice(lang: &str, text: &str) -> (&'static str, &'static str) {
    let tag = lang.trim().to_ascii_lowercase().replace('_', "-");
    match tag.as_str() {
        s if s.starts_with("zh-tw") || s.starts_with("zh-cht") || s.starts_with("zh-hant") => {
            ("zh-TW", "HsiaoChenNeural")
        }
        s if s.starts_with("zh-hk") || s.starts_with("yue") => ("zh-HK", "HiuGaaiNeural"),
        s if s.starts_with("zh") => ("zh-CN", "XiaoxiaoNeural"),
        s if s.starts_with("ja") => ("ja-JP", "NanamiNeural"),
        s if s.starts_with("ko") => ("ko-KR", "SunHiNeural"),
        s if s.starts_with("fr") => ("fr-FR", "DeniseNeural"),
        s if s.starts_with("de") => ("de-DE", "KatjaNeural"),
        s if s.starts_with("es") => ("es-ES", "ElviraNeural"),
        s if s.starts_with("ru") => ("ru-RU", "SvetlanaNeural"),
        s if s.starts_with("pt-pt") => ("pt-PT", "RaquelNeural"),
        s if s.starts_with("pt") => ("pt-BR", "FranciscaNeural"),
        s if s.starts_with("it") => ("it-IT", "ElsaNeural"),
        s if s.starts_with("ar") => ("ar-SA", "ZariyahNeural"),
        s if s.starts_with("th") => ("th-TH", "PremwadeeNeural"),
        s if s.starts_with("vi") => ("vi-VN", "HoaiMyNeural"),
        s if s.starts_with("id") => ("id-ID", "GadisNeural"),
        s if s.starts_with("nl") => ("nl-NL", "ColetteNeural"),
        s if s.starts_with("tr") => ("tr-TR", "EmelNeural"),
        s if s.starts_with("hi") => ("hi-IN", "SwaraNeural"),
        s if s.starts_with("uk") => ("uk-UA", "PolinaNeural"),
        s if s.starts_with("pl") => ("pl-PL", "ZofiaNeural"),
        s if s.starts_with("en") => ("en-US", "JennyNeural"),
        _ => {
            if text.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c)) {
                ("ja-JP", "NanamiNeural")
            } else if text.chars().any(|c| ('\u{ac00}'..='\u{d7af}').contains(&c)) {
                ("ko-KR", "SunHiNeural")
            } else if text.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
                ("zh-CN", "XiaoxiaoNeural")
            } else if text.chars().any(|c| ('\u{0400}'..='\u{04ff}').contains(&c)) {
                ("ru-RU", "SvetlanaNeural")
            } else {
                ("en-US", "JennyNeural")
            }
        }
    }
}

fn xml_escape_chunks(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut cur = String::new();
    let mut last_boundary: Option<usize> = None;
    for ch in text.chars() {
        let escaped: &str = match ch {
            '&' => "&amp;",
            '<' => "&lt;",
            '>' => "&gt;",
            '"' => "&quot;",
            '\'' => "&apos;",
            c if c.is_control() && c != '\n' && c != '\t' => " ",
            _ => "",
        };
        let add_len = if escaped.is_empty() { ch.len_utf8() } else { escaped.len() };
        if cur.len() + add_len > MAX_CHUNK_BYTES {
            let cut = last_boundary.unwrap_or(cur.len());
            let head = cur[..cut].trim().to_owned();
            if !head.is_empty() {
                chunks.push(head);
            }
            cur = cur[cut..].to_owned();
            last_boundary = None;
        }
        if escaped.is_empty() {
            cur.push(ch);
        } else {
            cur.push_str(escaped);
        }
        if cur.len() >= MAX_CHUNK_BYTES / 2
            && matches!(ch, ' ' | '\n' | '.' | '!' | '?' | '。' | '！' | '？' | ';' | '；')
        {
            last_boundary = Some(cur.len());
        }
    }
    let tail = cur.trim().to_owned();
    if !tail.is_empty() {
        chunks.push(tail);
    }
    chunks
}

fn connection_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

fn edge_timestamp() -> String {
    let now = OffsetDateTime::now_utc();
    format!(
        "{} {} {:02} {:04} {:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
        &now.weekday().to_string()[..3],
        &now.month().to_string()[..3],
        now.day(),
        now.year(),
        now.hour(),
        now.minute(),
        now.second(),
    )
}

async fn synthesize_chunk(
    ep: &Endpoint,
    escaped_text: &str,
    locale: &str,
    voice_name: &str,
) -> Result<Vec<u8>, TranslateError> {
    let unix_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let gec = sec_ms_gec(unix_secs);
    let cid = connection_id();
    let url = format!(
        "{}?{}={}&Sec-MS-GEC={}&Sec-MS-GEC-Version={}&ConnectionId={}",
        ep.url, ep.token_param, TRUSTED_CLIENT_TOKEN, gec, SEC_MS_GEC_VERSION, cid
    );

    let mut req = url
        .into_client_request()
        .map_err(|e| TranslateError::Message(format!("Edge TTS URL error: {e}")))?;
    let headers = req.headers_mut();
    let ua = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{EDGE_MAJOR}.0.0.0 Safari/537.36 Edg/{EDGE_MAJOR}.0.0.0"
    );
    headers.insert("User-Agent", HeaderValue::from_str(&ua).unwrap());
    headers.insert(
        "Origin",
        HeaderValue::from_static("chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold"),
    );
    headers.insert("Accept-Language", HeaderValue::from_static("en-US,en;q=0.9"));
    headers.insert("Cache-Control", HeaderValue::from_static("no-cache"));
    headers.insert("Pragma", HeaderValue::from_static("no-cache"));
    let cookie = format!("muid={};", connection_id().to_ascii_uppercase());
    headers.insert("Cookie", HeaderValue::from_str(&cookie).unwrap());

    let (mut ws, _) = tokio::time::timeout(
        Duration::from_secs(8),
        tokio_tungstenite::connect_async(req),
    )
    .await
    .map_err(|_| TranslateError::Message("Edge TTS handshake timeout".into()))?
    .map_err(|e| TranslateError::Message(format!("Edge TTS handshake failed: {e}")))?;

    let ts = edge_timestamp();
    let config_json = format!(
        r#"{{"context":{{"synthesis":{{"audio":{{"metadataoptions":{{"sentenceBoundaryEnabled":false,"wordBoundaryEnabled":false}},"outputFormat":"{DEFAULT_OUTPUT_FORMAT}"}}}}}}}}"#
    );
    let config_msg = format!(
        "X-Timestamp:{ts}\r\nContent-Type:application/json; charset=utf-8\r\nPath:speech.config\r\n\r\n{config_json}\r\n"
    );
    ws.send(Message::Text(config_msg.into()))
        .await
        .map_err(|e| TranslateError::Message(format!("Edge TTS send config: {e}")))?;

    let voice = format!("Microsoft Server Speech Text to Speech Voice ({locale}, {voice_name})");
    let ssml = format!(
        r#"<speak version="1.0" xmlns="http://www.w3.org/2001/10/synthesis" xml:lang="{locale}"><voice name="{voice}"><prosody rate="+0%" pitch="+0Hz" volume="+0%">{escaped_text}</prosody></voice></speak>"#
    );
    let ssml_msg = format!(
        "X-RequestId:{}\r\nContent-Type:application/ssml+xml\r\nX-Timestamp:{ts}Z\r\nPath:ssml\r\n\r\n{ssml}",
        connection_id()
    );
    ws.send(Message::Text(ssml_msg.into()))
        .await
        .map_err(|e| TranslateError::Message(format!("Edge TTS send ssml: {e}")))?;

    let mut audio = Vec::new();
    while let Some(msg) = tokio::time::timeout(Duration::from_secs(12), ws.next())
        .await
        .map_err(|_| TranslateError::Message("Edge TTS read timeout".into()))?
    {
        match msg.map_err(|e| TranslateError::Message(format!("Edge TTS ws error: {e}")))? {
            Message::Text(txt) => {
                if txt.contains("Path:turn.end") {
                    break;
                }
            }
            Message::Binary(bin) => {
                if bin.len() >= 2 {
                    let hdr_len = u16::from_be_bytes([bin[0], bin[1]]) as usize;
                    let start = 2 + hdr_len;
                    if start < bin.len() {
                        let hdr = std::str::from_utf8(&bin[2..start]).unwrap_or("");
                        if hdr.contains("Path:audio") {
                            audio.extend_from_slice(&bin[start..]);
                        }
                    }
                }
            }
            Message::Close(_) => break,
            _ => {}
        }
    }
    let _ = ws.close(None).await;
    if audio.is_empty() {
        return Err(TranslateError::Message("Edge TTS returned empty audio".into()));
    }
    Ok(audio)
}

pub struct EdgeTtsClient;

impl EdgeTtsClient {
    pub async fn synthesize(text: &str, lang: &str) -> Result<Vec<u8>, TranslateError> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        let (locale, voice) = resolve_voice(lang, trimmed);
        let chunks = xml_escape_chunks(trimmed);
        let mut all = Vec::new();
        for chunk in chunks {
            match synthesize_chunk(&EDGE_ENDPOINT, &chunk, locale, voice).await {
                Ok(bytes) => all.extend_from_slice(&bytes),
                Err(_) => {
                    let bytes = synthesize_chunk(&BING_ENDPOINT, &chunk, locale, voice).await?;
                    all.extend_from_slice(&bytes);
                }
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sec_ms_gec_format_and_deterministic() {
        let g1 = sec_ms_gec(1_700_000_100);
        let g2 = sec_ms_gec(1_700_000_200); // same 5-minute window
        assert_eq!(g1, g2);
        let (prefix, sha) = g1.split_once('-').unwrap();
        assert_eq!(prefix.len(), 16);
        assert_eq!(sha.len(), 64);
        assert!(g1.chars().all(|c| c == '-' || c.is_ascii_hexdigit()));
    }

    #[test]
    fn resolves_major_voices() {
        assert_eq!(resolve_voice("zh-CHS", "你好"), ("zh-CN", "XiaoxiaoNeural"));
        assert_eq!(resolve_voice("en", "hello"), ("en-US", "JennyNeural"));
        assert_eq!(resolve_voice("ja", "こんにちは"), ("ja-JP", "NanamiNeural"));
        assert_eq!(resolve_voice("auto", "안녕하세요"), ("ko-KR", "SunHiNeural"));
    }
}
