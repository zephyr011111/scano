//! Cluster first, populate translated_text, then call render_session.
use crate::model::*;
use cosmic_text::{FontSystem, SwashCache};
use image::RgbaImage;
use std::sync::{Arc, LazyLock};

mod paint;
mod render;
pub use paint::{analyze_and_inpaint, analyze_and_inpaint_translated, contrast_ratio, ensure_wcag_contrast};
pub use render::layout_and_rasterize;

/// Matches hard leading list markers (`1.`, `2)`, `3）`, `4、`, bullets, `[x]`/`[ ]`,
/// circled numerals `①..=⑳`, `・`, `–`, `—`, `✓`, `✔`, `☑`, `➤`, `→`),
/// excluding inline bracketed heading tags (`【...】`, `「...」`, `『...』`).
fn is_hard_list_prefix(text: &str) -> bool {
    let s = text.trim_start();
    let Some(first) = s.chars().next() else {
        return false;
    };
    if matches!(
        first,
        '•' | '·' | '・' | '-' | '–' | '—' | '*' | '▪' | '▸' | '◆' | '●' | '○'
            | '■' | '□' | '✓' | '✔' | '☑' | '➤' | '→' | '①'..='⑳'
    ) {
        return true;
    }
    if first == '[' {
        let mut chars = s.chars().skip(1);
        return matches!(chars.next(), Some(' ' | 'x' | 'X')) && chars.next() == Some(']');
    }
    if first.is_ascii_digit() {
        let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
        return rest.starts_with(['.', ')', '）', '、']);
    }
    false
}

/// Matches leading list markers: `1.`, `2)`, `3）`, `4、`, bullet glyphs, `[x]`/`[ ]`, or `【`.
fn is_list_prefix(text: &str) -> bool {
    is_hard_list_prefix(text) || text.trim_start().starts_with('【')
}

/// True when a line appears to be vertically oriented (e.g. stacked Japanese/Chinese column).
pub(crate) fn is_vertical_line(line: &OcrLine) -> bool {
    let r = line.bbox;
    if r.w < 2.0 || r.h < 2.0 {
        return false;
    }
    let ratio = r.h / r.w;
    let chars = line.text.trim().chars().count();
    (chars >= 2 && ratio >= 2.2) || (chars >= 3 && ratio >= 1.8)
}

/// True for scripts written without inter-word spaces (Han, Kana, Thai, Lao, Khmer).
pub(crate) fn is_no_space_script(c: char) -> bool {
    is_cjk_char(c)
        || matches!(
            c as u32,
            0x0E00..=0x0EFF | 0x1780..=0x17FF
        )
}

fn is_opening_punct(c: char) -> bool {
    matches!(c, '(' | '[' | '{' | '（' | '【' | '《' | '「' | '『' | '“' | '‘' | '«')
}

fn is_closing_or_pause_punct(c: char) -> bool {
    matches!(
        c,
        ',' | '.' | ';' | ':' | '!' | '?' | ')' | ']' | '}'
            | '，' | '。' | '；' | '：' | '！' | '？' | '）' | '】' | '》' | '」' | '』' | '、'
            | '”' | '’' | '»' | '،' | '؛' | '؟'
    )
}

fn is_fullwidth_cjk_punct(c: char) -> bool {
    matches!(
        c,
        '，' | '。' | '；' | '：' | '！' | '？' | '）' | '】' | '》' | '」' | '』' | '、'
            | '（' | '【' | '《' | '「' | '『' | '“' | '”' | '‘' | '’' | '—' | '…'
    )
}

/// Appends `seg` onto `out`, handling English line-break hyphenation (`inter-` + `national`),
/// French/English apostrophes (`l’` + `économie`), punctuation attachments (`Hello` + `, world`,
/// `مرحبا` + `، بالعالم`), and CJK/no-space scripts (`你好，` + `世界`).
fn join_text_pair(out: &mut String, seg: &str) {
    let seg = seg.trim();
    if seg.is_empty() {
        return;
    }
    if out.is_empty() {
        out.push_str(seg);
        return;
    }
    if out.ends_with('-') && !out.ends_with("--") {
        let mut rev = out.chars().rev();
        let _ = rev.next();
        if let Some(before_hyphen) = rev.next()
            && before_hyphen.is_ascii_alphabetic()
            && let Some(next_c) = seg.chars().next()
        {
            if next_c.is_ascii_lowercase() {
                out.pop();
                out.push_str(seg);
                return;
            }
            if next_c.is_ascii_uppercase() {
                out.push_str(seg);
                return;
            }
        }
    }
    let prev_c = out.chars().last();
    let next_c = seg.chars().next();
    let no_space = (prev_c.is_some_and(|p| {
        matches!(p, '\'' | '’')
            || is_opening_punct(p)
            || is_fullwidth_cjk_punct(p)
            || is_no_space_script(p)
    }) && next_c.is_some_and(|n| {
        is_no_space_script(n) || is_fullwidth_cjk_punct(n) || is_closing_or_pause_punct(n)
    }))
        || prev_c.is_some_and(|p| matches!(p, '\'' | '’') || is_opening_punct(p))
        || next_c.is_some_and(is_closing_or_pause_punct)
        || (prev_c.is_some_and(is_no_space_script) && next_c.is_some_and(is_no_space_script));
    if !no_space {
        out.push(' ');
    }
    out.push_str(seg);
}

/// Joins OCR lines into source text, suppressing spaces between CJK/Kana/no-space scripts,
/// merging line-break hyphens, and keeping punctuation/apostrophes attached.
fn join_lines_smart(lines: &[OcrLine]) -> String {
    let mut out = String::new();
    for line in lines {
        join_text_pair(&mut out, &line.text);
    }
    out
}

/// Assigns deterministic integer row bands and sorts lines in strict weak order
/// `(band_idx, x, y)` so Rust 1.81+ `driftsort` can never panic on overlapping boxes.
pub fn sort_lines_reading_order(lines: &mut [OcrLine]) {
    if lines.len() <= 1 {
        return;
    }
    lines.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    let mut bands: Vec<(f32, f32, usize)> = Vec::new();
    let mut tagged: Vec<(usize, OcrLine)> = Vec::with_capacity(lines.len());
    for l in lines.iter().cloned() {
        let cy = l.bbox.center_y();
        let lh = l.bbox.h.max(1.0);
        let found = bands.iter().position(|&(ref_cy, ref_h, _)| {
            let min_h = ref_h.min(lh);
            let ov_y = ((ref_cy + ref_h * 0.5).min(l.bbox.bottom())
                - (ref_cy - ref_h * 0.5).max(l.bbox.y))
            .max(0.0);
            ov_y >= 0.5 * min_h
        });
        let band_idx = if let Some(bi) = found {
            bands[bi].0 = (bands[bi].0 + cy) * 0.5;
            bands[bi].1 = bands[bi].1.max(lh);
            bands[bi].2
        } else {
            let idx = bands.len();
            bands.push((cy, lh, idx));
            idx
        };
        tagged.push((band_idx, l));
    }
    tagged.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.bbox.x.total_cmp(&b.1.bbox.x))
            .then_with(|| a.1.bbox.y.total_cmp(&b.1.bbox.y))
    });
    for (dst, (_, src)) in lines.iter_mut().zip(tagged) {
        *dst = src;
    }
}

/// Strict weak-order sort for `LogicalLine` slices using deterministic integer row bands.
fn sort_logical_lines_reading_order(lines: &mut [LogicalLine]) {
    if lines.len() <= 1 {
        return;
    }
    lines.sort_by(|a, b| {
        a.line
            .bbox
            .y
            .total_cmp(&b.line.bbox.y)
            .then(a.line.bbox.x.total_cmp(&b.line.bbox.x))
    });
    let mut bands: Vec<(f32, f32, usize)> = Vec::new();
    let mut tagged: Vec<(usize, LogicalLine)> = Vec::with_capacity(lines.len());
    for l in lines.iter().cloned() {
        let cy = l.line.bbox.center_y();
        let lh = l.line.bbox.h.max(1.0);
        let found = bands.iter().position(|&(ref_cy, ref_h, _)| {
            let min_h = ref_h.min(lh);
            let ov_y = ((ref_cy + ref_h * 0.5).min(l.line.bbox.bottom())
                - (ref_cy - ref_h * 0.5).max(l.line.bbox.y))
            .max(0.0);
            ov_y >= 0.55 * min_h
        });
        let band_idx = if let Some(bi) = found {
            bands[bi].0 = (bands[bi].0 + cy) * 0.5;
            bands[bi].1 = bands[bi].1.max(lh);
            bands[bi].2
        } else {
            let idx = bands.len();
            bands.push((cy, lh, idx));
            idx
        };
        tagged.push((band_idx, l));
    }
    tagged.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.line.bbox.x.total_cmp(&b.1.line.bbox.x))
            .then_with(|| a.1.line.bbox.y.total_cmp(&b.1.line.bbox.y))
    });
    for (dst, (_, src)) in lines.iter_mut().zip(tagged) {
        *dst = src;
    }
}

fn overlap(a: RectF, b: RectF) -> f32 {
    a.right().min(b.right()) - a.x.max(b.x)
}

fn has_left_bullet(img: &RgbaImage, r: RectF, h: f32) -> bool {
    let x0 = (r.x - 1.8 * h).floor().max(0.) as u32;
    let x1 = (r.x - 0.15 * h).ceil().clamp(0., img.width() as f32) as u32;
    let y0 = r.y.floor().max(0.) as u32;
    let y1 = r.bottom().ceil().clamp(0., img.height() as f32) as u32;
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return false;
    }
    let mut lumas = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            let [cr, cg, cb, _] = img[(x, y)].0;
            lumas.push((cr as f32 + 2. * cg as f32 + cb as f32) * 0.25);
        }
    }
    if lumas.is_empty() {
        return false;
    }
    let mut sorted = lumas.clone();
    sorted.sort_by(f32::total_cmp);
    let bg = sorted[sorted.len() / 2];

    let mut ink_count = 0u32;
    let mut min_x = u32::MAX;
    let mut max_x = 0u32;
    let mut min_y = u32::MAX;
    let mut max_y = 0u32;
    let w = (x1 - x0) as usize;
    for (idx, &l) in lumas.iter().enumerate() {
        if (l - bg).abs() > 45. {
            let x = x0 + (idx % w) as u32;
            let y = y0 + (idx / w) as u32;
            ink_count += 1;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    if ink_count < 4 {
        return false;
    }
    let area = lumas.len() as f32;
    let ink_w = (max_x - min_x + 1) as f32;
    let ink_h = (max_y - min_y + 1) as f32;
    (ink_count as f32) <= 0.45 * area && ink_w <= 1.1 * h && ink_h <= 0.85 * h
}

fn divider(img: &RgbaImage, a: RectF, b: RectF) -> bool {
    let left = a.x.max(b.x).ceil() as u32;
    let right = a.right().min(b.right()) as u32;
    let h = img.height();
    if right <= left || h < 4 { return false; }
    let row = |y: u32| {
        let mut sum = 0.;
        let mut sq = 0.;
        for x in left..right {
            let [r,g,b,_] = img[(x,y)].0;
            let l = (r as f32 + 2.*g as f32 + b as f32)/4.;
            sum += l;
            sq += l*l;
        }
        let n = (right-left) as f32;
        (sum/n, sq/n - (sum/n).powi(2))
    };
    let y_start = (a.bottom().ceil() as u32).max(1);
    let y_end = (b.y as u32).min(h - 1);
    if y_start >= y_end { return false; }
    (y_start..y_end).any(|y| {
        let (mean, variance) = row(y);
        let (prev, _) = row(y - 1);
        let (next, _) = row(y + 1);
        // Require a crisp thin rule (contrast against BOTH neighbors) or a very sharp
        // solid-band transition, avoiding soft blurred bokeh gradients on photos.
        let d_prev = mean - prev;
        let d_next = mean - next;
        let is_thin_rule = d_prev.abs() > 28. && d_next.abs() > 28. && d_prev * d_next > 0.;
        let is_hard_edge = (d_prev.abs().max(d_next.abs()) > 48.) && variance < 16.;
        variance < 36. && (is_thin_rule || is_hard_edge)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TextEnd {
    StrongTerminal,
    Open,
    Unknown,
}

pub(crate) fn is_cjk_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF
            | 0x3400..=0x4DBF
            | 0xF900..=0xFAFF
            | 0x3040..=0x30FF
            | 0x31F0..=0x31FF
    )
}

fn classify_text_end(text: &str) -> TextEnd {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return TextEnd::Unknown;
    }
    let stripped = trimmed.trim_end_matches(|c: char| {
        matches!(c, '"' | '\'' | '”' | '’' | ')' | '）' | ']' | '】' | '》' | '」')
    });
    let Some(last) = stripped.chars().last() else {
        return TextEnd::Unknown;
    };
    if matches!(last, '!' | '?' | '。' | '！' | '？' | '…') {
        return TextEnd::StrongTerminal;
    }
    if last == '.' {
        let lower = stripped.to_ascii_lowercase();
        let is_abbrev = ["dr.", "mr.", "mrs.", "ms.", "vs.", "etc.", "e.g.", "i.e.", "no."]
            .iter()
            .any(|ab| lower.ends_with(ab));
        return if is_abbrev { TextEnd::Unknown } else { TextEnd::StrongTerminal };
    }
    if matches!(last, ',' | ';' | ':' | '-' | '—' | '–' | '(' | '（' | '/' | '、' | '，' | '；' | '：') {
        return TextEnd::Open;
    }
    if let Some(word) = stripped.split_whitespace().last() {
        let lower = word.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            // English
            "of" | "to" | "in" | "on" | "for" | "with" | "and" | "or" | "by" | "at"
                | "from" | "the" | "a" | "an" | "upon" | "into" | "onto" | "without"
                | "through" | "that" | "which" | "as" | "is" | "are" | "was" | "were"
                | "be" | "been" | "being" | "your" | "our" | "their" | "its" | "his" | "her"
                // German
                | "der" | "die" | "das" | "und" | "oder" | "von" | "für" | "mit" | "auf"
                | "zu" | "im" | "den" | "des" | "dem" | "ein" | "eine" | "nicht"
                // French
                | "le" | "la" | "les" | "de" | "du" | "et" | "ou" | "pour" | "avec"
                | "dans" | "sur" | "par" | "un" | "une" | "en" | "aux" | "au"
                // Spanish
                | "el" | "los" | "las" | "del" | "y" | "o" | "para" | "con" | "por" | "una"
                // Russian
                | "и" | "или" | "в" | "на" | "с" | "по" | "для" | "к" | "от" | "из" | "за" | "не"
        ) {
            return TextEnd::Open;
        }
    }
    TextEnd::Unknown
}

fn starts_continuation(text: &str) -> bool {
    text.trim_start().chars().next().is_some_and(|c| {
        c.is_lowercase() || matches!(c, ',' | ';' | ')' | ']' | '，' | '、' | '；' | '）')
    })
}

/// Matches a leading paired bracket tag such as `【标题】`, `[Tip]`, `「注意」`, `『核心』`
/// (with an optional trailing colon `:` / `：`), returning the byte end offset in `text`.
/// Tolerates OCR full-width/half-width bracket mixing (`【...]` / `[...】`) and rejects
/// numeric citation markers like `[1]` or `[12]` and multi-sentence content.
pub(crate) fn bracket_prefix_end(text: &str) -> Option<usize> {
    let trimmed = text.trim_start();
    let lead_ws = text.len() - trimmed.len();
    let mut chars = trimmed.char_indices();
    let (_, open) = chars.next()?;
    let is_close = match open {
        '【' | '[' => |c: char| matches!(c, '】' | ']'),
        '「' | '『' => |c: char| matches!(c, '」' | '』'),
        '«' => |c: char| c == '»',
        _ => return None,
    };
    let open_len = open.len_utf8();
    let (close_idx, close_ch) = trimmed[open_len..]
        .char_indices()
        .find(|&(_, c)| is_close(c))?;
    let inner = trimmed[open_len..open_len + close_idx].trim();
    let inner_chars = inner.chars().count();
    if inner_chars == 0 {
        return None;
    }
    // Reject citation numbers like `[1]` / `[12]` / `[1,2]` and nested/sentence punctuation.
    if inner.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '-' | ' ' | '–')) {
        return None;
    }
    if inner.chars().any(|c| matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | '\n' | '\r') || c == open) {
        return None;
    }
    let mut end = open_len + close_idx + close_ch.len_utf8();
    if let Some(next_ch) = trimmed[end..].chars().next()
        && matches!(next_ch, ':' | '：')
    {
        end += next_ch.len_utf8();
    } else if matches!(open, '「' | '『') {
        // Inline quoted phrases starting a Japanese/Chinese sentence (e.g. `「読みやすさ」とは、...`)
        // are prose quotes, not bold heading labels.
        let rest = trimmed[end..].trim_start();
        if [
            "とは", "は", "が", "を", "に", "で", "と", "も", "の",
            "是", "指", "的", "在", "等", "也", "都", "并", "或", "、", "，",
        ]
        .iter()
        .any(|p| rest.starts_with(p))
        {
            return None;
        }
    }
    Some(lead_ws + end)
}

/// Finds the first heading colon (`:` or `：`) in `text`, skipping URL schemes (`://`)
/// and inline numeric timestamps/ratios (`12:30`, `2026年12月30日12:30`, `16:9`).
pub(crate) fn find_heading_colon(text: &str) -> Option<(usize, char)> {
    for (idx, ch) in text.char_indices() {
        if ch != ':' && ch != '：' {
            continue;
        }
        let before = &text[..idx];
        let after = &text[idx + ch.len_utf8()..];
        if after.trim_start().starts_with("//") {
            return None;
        }
        if ch == ':'
            && before.chars().last().is_some_and(|c| c.is_ascii_digit())
            && after.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            continue;
        }
        return Some((idx, ch));
    }
    None
}

fn is_cn_numeral(c: char) -> bool {
    matches!(c, '一' | '二' | '三' | '四' | '五' | '六' | '七' | '八' | '九' | '十' | '百' | '千' | '万' | '零' | '〇')
}

/// Returns true when `text` ends with or contains a body-prose sentence terminator
/// (`.`, `。`, `;`, `；` at the end, or `。`, `；`, or sentence-breaking `.<whitespace>` inside),
/// while ignoring version numbers (`v1.4.0`), decimals (`1.5`), section numbering (`1. Introduction`),
/// identifiers (`Node.js`), and common abbreviations (`Dr.`, `vs.`, `e.g.`).
pub fn has_body_sentence_period(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.ends_with(['.', '。', ';', '；']) {
        return true;
    }
    if trimmed.contains(['。', '；']) {
        return true;
    }
    for (idx, ch) in trimmed.char_indices() {
        if ch != '.' {
            continue;
        }
        let next = trimmed[idx + 1..].chars().next();
        if !next.is_some_and(char::is_whitespace) {
            continue;
        }
        let before = trimmed[..idx].trim_start();
        // Allow leading outline numbering like `1. Title`, `1.2. Title`, or `A. Title`.
        let is_outline_num = !before.is_empty()
            && (before.bytes().all(|b| b.is_ascii_digit() || b == b'.')
                || (before.len() == 1 && before.as_bytes()[0].is_ascii_uppercase()));
        if is_outline_num {
            continue;
        }
        let last_word = before
            .rsplit(|c: char| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '\''))
            .next()
            .unwrap_or("");
        let lower = last_word.to_ascii_lowercase();
        let is_abbrev = matches!(
            lower.as_str(),
            "dr" | "mr" | "mrs" | "ms" | "prof" | "st" | "no" | "vs" | "etc"
                | "e.g" | "i.e" | "inc" | "ltd" | "jr" | "sr" | "vol" | "fig"
                | "ch" | "sec"
        );
        if !is_abbrev {
            return true;
        }
    }
    false
}

/// Detects standalone structured heading lines following standard Chinese/English
/// document parsing rules (MinerU / Docling / GB/T 9704):
/// - Leading bracketed headings (`【注意事项】`, `[Core Features]`, `【核心】简短或长标题`)
/// - Chinese chapters/sections (`第一章 简介`, `第3节 安装`, `一、概述`, `（一）背景`)
/// - Multi-level numeric headings (`1.1 Overview`, `2.3.1 架构设计`)
/// - English chapter/section/part headings (`Chapter 1 ...`, `Section 2 ...`, `Part 3 ...`)
/// - Markdown hashes (`# Heading`, `## 小节`) and ALL-CAPS English headings (`KEY FEATURES`)
fn is_explicit_heading_line(text: &str) -> bool {
    let trimmed = text.trim();
    let char_count = trimmed.chars().count();
    if char_count < 2 {
        return false;
    }
    if has_body_sentence_period(trimmed) {
        return false;
    }

    // 1. Leading bracketed tag: standalone `【标题】` / `« Titre ? »` or `【标签】无句号无逗号标题` (no body prose).
    if let Some(end) = bracket_prefix_end(trimmed) {
        let rest = trimmed[end..].trim();
        if rest.is_empty() {
            return true;
        }
        return !rest.chars().any(|c| matches!(c, ',' | '，' | ';' | '；'));
    }
    if trimmed.starts_with('«') && trimmed.ends_with('»') {
        let inner = trimmed
            .trim_start_matches('«')
            .trim_end_matches('»')
            .trim();
        if !inner.is_empty() && !inner.contains(['\n', '\r', '«']) && !has_body_sentence_period(inner) {
            return true;
        }
    }

    // 2. Markdown heading (`# Title` .. `###### Title`).
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') && !trimmed[hashes..].trim().is_empty() {
        return true;
    }

    // 3. Chinese chapter/section (`第[0-9一二三...]+[章节篇回部条讲课]`).
    if let Some(rest) = trimmed.strip_prefix('第') {
        let num_bytes: usize = rest
            .chars()
            .take_while(|&c| c.is_ascii_digit() || is_cn_numeral(c))
            .map(char::len_utf8)
            .sum();
        if num_bytes > 0
            && rest[num_bytes..]
                .chars()
                .next()
                .is_some_and(|c| matches!(c, '章' | '节' | '篇' | '回' | '部' | '条' | '讲' | '课'))
        {
            return true;
        }
    }

    // 4. Chinese official outline numbering (`一、...`, `（一）...`, `(一)...`).
    {
        let cn_bytes: usize = trimmed
            .chars()
            .take_while(|&c| is_cn_numeral(c))
            .map(char::len_utf8)
            .sum();
        if cn_bytes > 0
            && let Some(after) = trimmed[cn_bytes..].strip_prefix('、')
            && !after.trim().is_empty()
        {
            return true;
        }
        for (open, close) in [('（', '）'), ('(', ')')] {
            if let Some(after_open) = trimmed.strip_prefix(open) {
                let cn_len: usize = after_open
                    .chars()
                    .take_while(|&c| is_cn_numeral(c))
                    .map(char::len_utf8)
                    .sum();
                if cn_len > 0
                    && let Some(after_close) = after_open[cn_len..].strip_prefix(close)
                    && !after_close.trim().is_empty()
                {
                    return true;
                }
            }
        }
    }

    // 5. Multi-level numeric heading (`1.1 ...`, `2.3.1 ...`).
    {
        let first_tok = trimmed.split_whitespace().next().unwrap_or("");
        let tok_clean = first_tok.trim_end_matches('.');
        let parts: Vec<&str> = tok_clean.split('.').collect();
        if parts.len() >= 2
            && parts.len() <= 4
            && parts.iter().all(|p| !p.is_empty() && p.len() <= 3 && p.bytes().all(|b| b.is_ascii_digit()))
            && trimmed.len() > first_tok.len()
        {
            return true;
        }
    }

    // 6. English `Chapter N` / `Section N` / `Part N`.
    {
        let mut words = trimmed.split_whitespace();
        if let (Some(w0), Some(w1)) = (words.next(), words.next()) {
            let w0_low = w0.to_ascii_lowercase();
            let w1_clean = w1.trim_end_matches(|c: char| matches!(c, ':' | '.' | '-'));
            if matches!(w0_low.as_str(), "chapter" | "section" | "part")
                && !w1_clean.is_empty()
                && w1_clean.chars().all(|c| c.is_ascii_digit() || matches!(c, 'I' | 'V' | 'X' | '.'))
            {
                return true;
            }
        }
    }

    // 7. ALL-CAPS English heading (`KEY FEATURES`, `SYSTEM REQUIREMENTS`, ...).
    if !trimmed.chars().any(is_cjk_char) {
        let words: Vec<&str> = trimmed.split_whitespace().collect();
        let alpha_count = trimmed.chars().filter(|c| c.is_ascii_alphabetic()).count();
        if !words.is_empty()
            && alpha_count >= 4
            && trimmed.chars().all(|c| !c.is_ascii_lowercase())
        {
            return true;
        }
    }

    false
}

/// Structurally parses a leading "Title: body" / "标题：正文" or `【标签】正文` heading prefix
/// without relying on a brittle monolithic regex. Handles parentheses, hyphens, `&`, and digits
/// such as "Double Value Pack (2x20g):" or "Non-Greasy & Fast-Absorbing:".
fn has_heading_prefix(text: &str) -> bool {
    let trimmed = text.trim_start();
    if let Some(end) = bracket_prefix_end(trimmed)
        && !trimmed[end..].trim().is_empty()
    {
        return true;
    }
    let Some((colon_idx, colon_ch)) = find_heading_colon(trimmed) else {
        return false;
    };
    let prefix = trimmed[..colon_idx].trim();
    let body = trimmed[colon_idx + colon_ch.len_utf8()..].trim();
    if prefix.is_empty() || body.is_empty() {
        return false;
    }
    if prefix.chars().any(|c| matches!(c, '.' | '!' | '?' | '。' | '！' | '？' | ';' | '；')) {
        return false;
    }
    if prefix.chars().filter(|&c| matches!(c, ',' | '，')).count() > 1 {
        return false;
    }
    let first = prefix.chars().next().unwrap();
    if first.is_ascii_lowercase() {
        return false;
    }
    let char_count = prefix.chars().count();
    let has_cjk = prefix.chars().any(is_cjk_char);
    if has_cjk {
        return char_count >= 2;
    }
    if char_count < 2 {
        return false;
    }
    let words: Vec<&str> = prefix.split_whitespace().collect();
    if words.is_empty() {
        return false;
    }
    let title_words = words
        .iter()
        .filter(|w| {
            let lead = w.trim_start_matches(|c: char| matches!(c, '(' | '[' | '"' | '\''));
            lead.chars().next().is_some_and(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '&')
        })
        .count();
    if title_words * 2 >= words.len() {
        return true;
    }
    // Also accept sentence-case descriptive heading prefixes when followed by a capitalized clause
    // (e.g. "Long descriptive configuration title: When a colon prefix exceeds forty characters...").
    let starts_upper = first.is_uppercase();
    let body_starts_upper = body.chars().next().is_some_and(|c| c.is_uppercase());
    starts_upper && body_starts_upper && words.len() >= 2
}

#[derive(Clone, Debug)]
struct LogicalLine {
    line: OcrLine,
    fragment_count: usize,
    first_fragment_has_colon: bool,
    drop_cap_rect: Option<RectF>,
}

fn find_column_gutters(bands: &[Vec<OcrLine>], _median_h: f32) -> Vec<(f32, f32)> {
    if bands.len() < 2 {
        return Vec::new();
    }
    let mut candidate_gaps: Vec<(f32, f32)> = Vec::new();
    for band in bands {
        if band.len() < 2 {
            continue;
        }
        let mut sorted = band.clone();
        sorted.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        for pair in sorted.windows(2) {
            let local_h = ((pair[0].bbox.h + pair[1].bbox.h) * 0.5).max(4.0);
            let gx0 = pair[0].bbox.right();
            let gx1 = pair[1].bbox.x;
            if gx1 - gx0 >= 0.85 * local_h {
                candidate_gaps.push((gx0, gx1));
            }
        }
    }
    let mut gutters = Vec::new();
    for &(gx0, gx1) in &candidate_gaps {
        let mid = (gx0 + gx1) * 0.5;
        let mut support = 0usize;
        let mut crossed = false;
        for band in bands {
            let crosses = band.iter().any(|l| l.bbox.x < mid && l.bbox.right() > mid);
            if crosses {
                crossed = true;
                break;
            }
            let has_left = band.iter().any(|l| l.bbox.right() <= mid);
            let has_right = band.iter().any(|l| l.bbox.x >= mid);
            if has_left && has_right {
                support += 1;
            }
        }
        if !crossed && support >= 2 && !gutters.iter().any(|&(a, b)| mid >= a && mid <= b) {
            gutters.push((gx0, gx1));
        }
    }
    gutters
}

fn sanitize_lines(lines: &mut Vec<OcrLine>, img: &RgbaImage) {
    lines.retain_mut(|line| {
        let r = &mut line.bbox;
        if ![r.x, r.y, r.w, r.h].iter().all(|v| v.is_finite()) {
            return false;
        }
        r.w = r.right().min(img.width() as f32) - r.x.max(0.);
        r.h = r.bottom().min(img.height() as f32) - r.y.max(0.);
        r.x = r.x.max(0.);
        r.y = r.y.max(0.);
        r.w >= 1. && r.h >= 1. && !line.text.trim().is_empty()
    });
}

fn group_into_bands(mut lines: Vec<OcrLine>) -> Vec<Vec<OcrLine>> {
    lines.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    let mut bands: Vec<Vec<OcrLine>> = Vec::new();
    for line in lines {
        let mut placed = false;
        for band in &mut bands {
            let ref_cy = median_value(band.iter().map(|l| l.bbox.center_y()).collect());
            let ref_h = median_value(band.iter().map(|l| l.bbox.h).collect()).max(1.0);
            let min_h = ref_h.min(line.bbox.h).max(1.0);
            let ov_y = ((ref_cy + ref_h * 0.5).min(line.bbox.bottom())
                - (ref_cy - ref_h * 0.5).max(line.bbox.y))
            .max(0.0);
            if ov_y >= 0.55 * min_h && (ref_h - line.bbox.h).abs() <= 0.35 * min_h {
                band.push(line.clone());
                placed = true;
                break;
            }
        }
        if !placed {
            bands.push(vec![line]);
        }
    }
    bands
}

/// Detects a crisp vertical border/pill edge or background-color jump between two
/// horizontally adjacent fragments on the same row (prevents merging separate UI pills).
fn vertical_divider(img: &RgbaImage, a: RectF, b: RectF) -> bool {
    let x0 = (a.right().floor() as i32).max(0);
    let x1 = (b.x.ceil() as i32).min(img.width() as i32);
    let y0 = (a.y.max(b.y).floor() as i32).max(0);
    let y1 = (a.bottom().min(b.bottom()).ceil() as i32).min(img.height() as i32);
    if x1 <= x0 + 2 || y1 <= y0 + 2 {
        return false;
    }
    let col_luma = |x: i32| {
        let mut sum = 0.0_f32;
        let mut sq = 0.0_f32;
        let mut n = 0.0_f32;
        for y in y0..y1 {
            let [r, g, bl, _] = img[(x as u32, y as u32)].0;
            let l = (r as f32 + 2.0 * g as f32 + bl as f32) * 0.25;
            sum += l;
            sq += l * l;
            n += 1.0;
        }
        let mean = sum / n;
        (mean, (sq / n - mean * mean).max(0.0))
    };
    let mut prev = col_luma(x0).0;
    let mut jumps = 0u32;
    for x in (x0 + 1)..x1 {
        let (mean, var) = col_luma(x);
        if (mean - prev).abs() > 26.0 && var < 600.0 {
            jumps += 1;
            if jumps >= 2 {
                return true;
            }
        }
        prev = mean;
    }
    false
}

fn build_logical_lines(
    lines: Vec<OcrLine>,
    attached_dc: &[Option<RectF>],
    img: Option<&RgbaImage>,
) -> Vec<LogicalLine> {
    if lines.is_empty() {
        return Vec::new();
    }
    let tagged_in: Vec<(OcrLine, Option<RectF>)> = lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| (l, attached_dc.get(i).copied().flatten()))
        .collect();
    let median_h = median_value(tagged_in.iter().map(|(l, _)| l.bbox.h).collect()).max(4.0);
    let pure_lines: Vec<OcrLine> = tagged_in.iter().map(|(l, _)| l.clone()).collect();
    let bands = group_into_bands(pure_lines);
    let gutters = find_column_gutters(&bands, median_h);
    let find_dc = |l: &OcrLine| -> Option<RectF> {
        tagged_in
            .iter()
            .find(|(src, dc)| dc.is_some() && src.bbox == l.bbox && src.text == l.text)
            .and_then(|(_, dc)| *dc)
    };
    let mut out = Vec::with_capacity(bands.len());
    for mut band in bands {
        band.sort_by(|a, b| a.bbox.x.total_cmp(&b.bbox.x));
        let mut iter = band.into_iter();
        let Some(first) = iter.next() else { continue };
        let mut cur = LogicalLine {
            first_fragment_has_colon: first.text.trim_end().ends_with([':', '：']),
            fragment_count: 1,
            drop_cap_rect: find_dc(&first),
            line: first,
        };
        for next in iter {
            let h = (cur.line.bbox.h + next.bbox.h) * 0.5;
            let gap_x = next.bbox.x - cur.line.bbox.right();
            let crosses_gutter = gutters
                .iter()
                .any(|&(g0, g1)| cur.line.bbox.right() <= (g0 + g1) * 0.5 && next.bbox.x >= (g0 + g1) * 0.5);
            let pill_sep = gap_x > 0.55 * h && img.is_some_and(|im| vertical_divider(im, cur.line.bbox, next.bbox));
            if !crosses_gutter && !pill_sep && (-0.35 * h..=1.15 * h).contains(&gap_x) {
                let x = cur.line.bbox.x.min(next.bbox.x);
                let y = cur.line.bbox.y.min(next.bbox.y);
                let right = cur.line.bbox.right().max(next.bbox.right());
                let bottom = cur.line.bbox.bottom().max(next.bbox.bottom());
                join_text_pair(&mut cur.line.text, &next.text);
                cur.line.bbox = RectF { x, y, w: right - x, h: bottom - y };
                cur.line.confidence = (cur.line.confidence + next.confidence) * 0.5;
                cur.fragment_count += 1;
                if cur.drop_cap_rect.is_none() {
                    cur.drop_cap_rect = find_dc(&next);
                }
            } else {
                out.push(cur);
                cur = LogicalLine {
                    first_fragment_has_colon: next.text.trim_end().ends_with([':', '：']),
                    fragment_count: 1,
                    drop_cap_rect: find_dc(&next),
                    line: next,
                };
            }
        }
        out.push(cur);
    }
    out
}

struct ColumnModel {
    pitch: f32,
    s_eff: f32,
    has_pitch_model: bool,
    repeated_headings: bool,
}

fn estimate_column_model(lines: &[LogicalLine]) -> ColumnModel {
    let median_h = median_value(lines.iter().map(|l| l.line.bbox.h).collect()).max(4.0);
    let mut pitches = Vec::new();
    for pair in lines.windows(2) {
        let a = pair[0].line.bbox;
        let b = pair[1].line.bbox;
        if overlap(a, b) <= 0. || (a.h - b.h).abs() > 0.28 * a.h.min(b.h) {
            continue;
        }
        let p = b.center_y() - a.center_y();
        if (0.65 * median_h..=2.4 * median_h).contains(&p) {
            pitches.push(p);
        }
    }
    let (pitch, s_eff, has_pitch_model) = if pitches.len() >= 3 {
        let med = median_value(pitches.clone());
        let mad = median_value(pitches.iter().map(|&p| (p - med).abs()).collect());
        (med, (1.4826 * mad).max(0.14 * median_h), true)
    } else if !pitches.is_empty() {
        let med = median_value(pitches);
        (med, 0.12 * median_h, false)
    } else {
        (median_h * 1.25, 0.12 * median_h, false)
    };
    let heading_count = lines
        .iter()
        .filter(|l| has_heading_prefix(&l.line.text))
        .count();
    ColumnModel {
        pitch,
        s_eff,
        has_pitch_model,
        repeated_headings: heading_count >= 2,
    }
}

/// Estimates pitch/heading statistics over the subset of lines overlapping `target_box`
/// horizontally so multi-column pages do not cross-contaminate spacing models.
fn estimate_local_column_model(all: &[LogicalLine], target_box: RectF, fallback: &ColumnModel) -> ColumnModel {
    let local: Vec<LogicalLine> = all
        .iter()
        .filter(|l| {
            let ov = overlap(l.line.bbox, target_box);
            let min_w = l.line.bbox.w.min(target_box.w).max(1.0);
            ov >= min_w * 0.25
        })
        .cloned()
        .collect();
    if local.len() >= 3 {
        estimate_column_model(&local)
    } else {
        ColumnModel {
            pitch: fallback.pitch,
            s_eff: fallback.s_eff,
            has_pitch_model: fallback.has_pitch_model,
            repeated_headings: local.iter().filter(|l| has_heading_prefix(&l.line.text)).count() >= 2,
        }
    }
}

fn candidate(group: &[LogicalLine], next: &LogicalLine, col: &ColumnModel, img: &RgbaImage) -> Option<f32> {
    let last = group.last()?;
    let a = last.line.bbox;
    let b = next.line.bbox;
    let h = (a.h + b.h) * 0.5;
    let gap = b.y - a.bottom();
    let common = overlap(a, b);
    // Hard geometric boundaries
    // DBNet ink-tight boxes on the SAME CSS font size can vary by 30-45% (e.g. 14px vs 20px
    // depending on ascenders/descenders). When `next` sits at the exact column line pitch,
    // allow up to 45% ink-box height jitter; otherwise keep the strict 28% heading/body guard.
    let pitch = b.center_y() - a.center_y();
    let at_col_pitch = col.has_pitch_model && (pitch - col.pitch).abs() <= col.pitch * 0.16;
    let max_h_ratio = if at_col_pitch { 0.45 } else { 0.28 };
    if (a.h - b.h).abs() > max_h_ratio * a.h.min(b.h)
        || !(-0.15 * h..=0.85 * h).contains(&gap)
        || common <= 0.
    {
        return None;
    }
    let dx = a.x - b.x;
    let dr = a.right() - b.right();
    let first_line_indent = group.len() == 1 && dx > 0.45 * h && dx <= 2.8 * h;
    // OCR often includes a left bullet dot ("•") inside the first line's box,
    // shifting line 1 left relative to body lines 2..N (hanging indent).
    let hanging_bullet_indent = group.len() == 1 && (-dx) > 0.45 * h && (-dx) <= 2.2 * h;
    let indent = first_line_indent || hanging_bullet_indent;
    if group.len() == 1 && !indent && a.w < 0.72 * b.w {
        return None;
    }
    if has_left_bullet(img, b, h) && !has_left_bullet(img, a, h) {
        return None;
    }
    let center = (dx + dr).abs() * 0.5;
    let options = [
        (if indent { 0. } else { dx.abs() }, 0.5 * h),
        (center, if common / (a.w + b.w - common) >= 0.5 { 0.4 * h } else { -1. }),
        (dr.abs(), 0.4 * h),
    ];
    let (error, _) = options
        .into_iter()
        .filter(|(d, max)| d <= max)
        .min_by(|x, y| x.0.total_cmp(&y.0))?;
    if gap > 0. && divider(img, a, b) {
        return None;
    }

    // Hard structural boundary: repeated "Title: ..." heading pattern in this column
    let b_has_heading = has_heading_prefix(&next.line.text);
    if col.repeated_headings && b_has_heading {
        let same_col_headings = group
            .iter()
            .filter(|l| overlap(l.line.bbox, b) > 0. && has_heading_prefix(&l.line.text))
            .count();
        if same_col_headings >= 1 || group.len() <= 2 {
            return None;
        }
    }

    // Independent soft-evidence boundary scoring (positive => break, negative => continue)
    let a_end = classify_text_end(&last.line.text);
    let b_cont = starts_continuation(&next.line.text);
    let max_w = group.iter().map(|l| l.line.bbox.w).fold(0.0_f32, f32::max);

    let mut score = 0.0_f32;
    if b_has_heading {
        score += 2.5;
        if next.fragment_count >= 2 && next.first_fragment_has_colon {
            score += 1.0;
        }
    }
    if col.has_pitch_model {
        let z_pitch = (pitch - col.pitch) / col.s_eff;
        if z_pitch > 2.5 && pitch > col.pitch * 1.14 {
            score += 2.6;
        } else if z_pitch > 1.8 && pitch > col.pitch * 1.10 {
            score += 1.2;
        } else if z_pitch <= 1.2 {
            score -= 1.5;
        }
    } else if group.len() >= 2 {
        let intra_gap = median_value(
            group
                .windows(2)
                .map(|w| (w[1].line.bbox.y - w[0].line.bbox.bottom()).max(0.0))
                .collect(),
        );
        if gap > intra_gap.max(2.0) * 1.45 + 3.0 {
            score += 2.2;
        } else {
            score -= 1.2;
        }
    }
    if group.len() >= 2 {
        if a.w < 0.50 * max_w {
            score += 2.0;
        } else if a.w < 0.78 * max_w && a_end == TextEnd::StrongTerminal {
            score += 1.5;
        } else if a.w < 0.78 * max_w && a_end == TextEnd::Unknown {
            score += 0.4;
        } else if a.w >= 0.85 * max_w {
            score -= 0.8;
        }
    }
    match a_end {
        TextEnd::StrongTerminal => score += 0.5,
        TextEnd::Open => score -= 1.8,
        TextEnd::Unknown => {}
    }
    if b_cont {
        score -= 2.0;
    }

    if score > 0.0 {
        return None;
    }
    Some(gap + 1.5 * error)
}

fn detect_alignment(lines: &[OcrLine], line_h: f32) -> TextAlign {
    if lines.len() <= 1 {
        return TextAlign::Left;
    }
    let (min_x, max_x) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        (lo.min(l.bbox.x), hi.max(l.bbox.x))
    });
    let left_span = max_x - min_x;
    let (min_r, max_r) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        let r = l.bbox.right();
        (lo.min(r), hi.max(r))
    });
    let right_span = max_r - min_r;
    let (min_c, max_c) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        let c = (l.bbox.x + l.bbox.right()) * 0.5;
        (lo.min(c), hi.max(c))
    });
    let center_span = max_c - min_c;
    let (min_w, max_w) = lines.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
        (lo.min(l.bbox.w), hi.max(l.bbox.w))
    });
    let has_width_diff = max_w - min_w > 0.35 * line_h;

    let mut best: Option<(f32, TextAlign)> = None;
    if left_span <= 0.65 * line_h {
        best = Some((left_span, TextAlign::Left));
    }
    if right_span <= 0.50 * line_h {
        if best.is_none_or(|b| right_span + 0.01 < b.0) {
            best = Some((right_span, TextAlign::Right));
        }
    }
    if has_width_diff && center_span <= 0.45 * line_h {
        if best.is_none_or(|b| center_span + 0.01 < b.0) {
            best = Some((center_span, TextAlign::Center));
        }
    }
    if let Some((_, align)) = best {
        if align != TextAlign::Left && lines.len() >= 3 {
            let (tail_min_x, tail_max_x) = lines[1..].iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), l| {
                (lo.min(l.bbox.x), hi.max(l.bbox.x))
            });
            let tail_left_span = tail_max_x - tail_min_x;
            let first_indent = lines[0].bbox.x - tail_min_x;
            if ((1.2 * line_h..=2.8 * line_h).contains(&first_indent)
                || (-2.2 * line_h..=-0.45 * line_h).contains(&first_indent))
                && tail_left_span <= 0.65 * line_h
                && right_span > 0.5 * line_h
            {
                return TextAlign::Left;
            }
        }
        return align;
    }
    TextAlign::Left
}

fn drop_cap_needs_space(ch: char, rest: &str) -> bool {
    if rest.starts_with(char::is_whitespace) {
        return false;
    }
    if !matches!(ch, 'A' | 'I' | 'a') {
        return false;
    }
    let first_word = rest
        .split(|c: char| !c.is_ascii_alphabetic())
        .next()
        .unwrap_or("");
    if first_word.len() < 2 {
        return false;
    }
    let lower = first_word.to_ascii_lowercase();
    if ch == 'I' {
        matches!(
            lower.as_str(),
            "am" | "was" | "were" | "have" | "had" | "will" | "would" | "can" | "could"
                | "may" | "might" | "must" | "shall" | "should" | "do" | "did"
                | "believe" | "think" | "know" | "want" | "like" | "need" | "hope" | "feel"
                | "see" | "saw" | "hear" | "heard" | "love" | "hate" | "use" | "used"
                | "find" | "found" | "never" | "always" | "often" | "really" | "just"
                | "still" | "also" | "remember" | "recall" | "noticed" | "learned"
        )
    } else {
        matches!(
            lower.as_str(),
            "new" | "great" | "small" | "good" | "bad" | "long" | "short" | "big"
                | "simple" | "quick" | "single" | "few" | "lot" | "bit" | "modern"
                | "better" | "clear" | "brief" | "first" | "second" | "true" | "full"
                | "deep" | "wide" | "high" | "low" | "very" | "more" | "man" | "woman"
                | "person" | "place" | "world" | "time" | "day" | "way" | "part" | "step"
                | "guide" | "look" | "tale" | "story" | "note" | "list" | "team" | "user"
                | "fast" | "safe" | "clean" | "fresh" | "quiet" | "smart" | "strong"
                | "young" | "old" | "calm" | "dark" | "warm" | "cool" | "real" | "rare"
        )
    }
}

/// Detects oversized magazine/editorial drop caps (e.g. The Economist 2-4 line initial letter)
/// and stitches the initial letter onto the adjacent opening word (inserting a space only for
/// standalone words like `A new` / `I believe`), returning `(body_line_index -> drop_cap_rect)`
/// so inpainting erases the giant glyph without distorting paragraph `median_h`, reading order,
/// or alignment.
fn absorb_drop_caps(lines: &mut Vec<OcrLine>) -> Vec<(usize, RectF)> {
    if lines.len() < 2 {
        return Vec::new();
    }
    let body_heights: Vec<f32> = lines
        .iter()
        .filter(|l| !is_vertical_line(l) && l.text.trim().chars().count() >= 4)
        .map(|l| l.bbox.h)
        .collect();
    if body_heights.is_empty() {
        return Vec::new();
    }
    let ref_h = median_value(body_heights).max(4.0);
    let mut consumed = vec![false; lines.len()];
    let mut target_used = vec![false; lines.len()];
    let mut matches_found: Vec<(usize, usize)> = Vec::new();

    for dc_idx in 0..lines.len() {
        if consumed[dc_idx] {
            continue;
        }
        let dc = &lines[dc_idx];
        let trimmed = dc.text.trim();
        let mut chars = trimmed.chars();
        let Some(ch) = chars.next() else { continue };
        if chars.next().is_some() {
            continue;
        }
        if !(ch.is_alphabetic() || is_cjk_char(ch)) {
            continue;
        }
        let r = dc.bbox;
        if r.h < ref_h * 1.80 || r.h > ref_h * 6.0 || r.w > r.h * 1.35 {
            continue;
        }
        let mut best: Option<(usize, f32)> = None;
        for (ti, target) in lines.iter().enumerate() {
            if ti == dc_idx || consumed[ti] || target_used[ti] || is_vertical_line(target) {
                continue;
            }
            let tr = target.bbox;
            if tr.h > r.h * 0.62 || tr.h < r.h * 0.14 {
                continue;
            }
            let gap_x = tr.x - r.right();
            let top_diff = (tr.y - r.y).abs();
            if (-0.25 * tr.h..=1.8 * tr.h).contains(&gap_x)
                && top_diff <= tr.h * 0.9
                && r.bottom() >= tr.bottom() + tr.h * 0.35
                && target.text.trim().chars().count() >= 2
            {
                let score = top_diff + gap_x.abs();
                if best.is_none_or(|(_, bs)| score < bs) {
                    best = Some((ti, score));
                }
            }
        }
        if let Some((ti, _)) = best {
            consumed[dc_idx] = true;
            target_used[ti] = true;
            matches_found.push((dc_idx, ti));
        }
    }

    if matches_found.is_empty() {
        return Vec::new();
    }
    let mut attached_rects: Vec<Option<RectF>> = vec![None; lines.len()];
    for (dc_idx, ti) in matches_found {
        let ch_text = lines[dc_idx].text.trim().to_string();
        let ch = ch_text.chars().next().unwrap();
        let dc_rect = lines[dc_idx].bbox;
        let rest_raw = lines[ti].text.trim_start();
        let sep = if drop_cap_needs_space(ch, rest_raw) { " " } else { "" };
        lines[ti].text = format!("{ch_text}{sep}{rest_raw}");
        attached_rects[ti] = Some(dc_rect);
    }

    let mut new_lines = Vec::with_capacity(lines.len());
    let mut out_map = Vec::new();
    for (i, line) in lines.drain(..).enumerate() {
        if consumed[i] {
            continue;
        }
        let new_idx = new_lines.len();
        new_lines.push(line);
        if let Some(dc_rect) = attached_rects[i] {
            out_map.push((new_idx, dc_rect));
        }
    }
    *lines = new_lines;
    out_map
}

pub fn cluster_lines_to_paragraphs(mut lines: Vec<OcrLine>, img: &RgbaImage) -> Vec<ParagraphBlock> {
    sanitize_lines(&mut lines, img);
    let mut vertical_lines = Vec::new();
    let mut horizontal_lines = Vec::new();
    for l in lines {
        if is_vertical_line(&l) {
            vertical_lines.push(l);
        } else {
            horizontal_lines.push(l);
        }
    }
    let drop_caps = absorb_drop_caps(&mut horizontal_lines);
    let mut dc_per_line: Vec<Option<RectF>> = vec![None; horizontal_lines.len()];
    for (idx, dc_r) in drop_caps {
        dc_per_line[idx] = Some(dc_r);
    }

    let mut logical = build_logical_lines(horizontal_lines, &dc_per_line, Some(img));
    sort_logical_lines_reading_order(&mut logical);
    let global_col_model = estimate_column_model(&logical);
    let mut groups: Vec<Vec<LogicalLine>> = vec![];
    for line in logical {
        if !is_list_prefix(&line.line.text) {
            let local_col = estimate_local_column_model(&groups.iter().flatten().cloned().collect::<Vec<_>>(), line.line.bbox, &global_col_model);
            let best = groups.iter().enumerate().filter_map(|(i, lines)| {
                if let Some(cost) = candidate(lines, &line, &local_col, img) {
                    return Some((cost, i));
                }
                if let Some(dc_r) = lines.first().and_then(|f| f.drop_cap_rect) {
                    let last = lines.last()?;
                    let gap = line.line.bbox.y - last.line.bbox.bottom();
                    let h = (last.line.bbox.h + line.line.bbox.h) * 0.5;
                    let aligned_to_dc = (line.line.bbox.x - dc_r.x).abs() <= 0.85 * h;
                    let wrapped_beside_dc = line.line.bbox.y < dc_r.bottom() + 0.5 * h
                        && (line.line.bbox.x - last.line.bbox.x).abs() <= 0.85 * h;
                    let last_end = classify_text_end(&last.line.text);
                    if (aligned_to_dc || wrapped_beside_dc)
                        && last_end != TextEnd::StrongTerminal
                        && !is_explicit_heading_line(&line.line.text)
                        && (-0.15 * h..=1.15 * h).contains(&gap)
                        && (last.line.bbox.h - line.line.bbox.h).abs() <= 0.35 * h
                        && !divider(img, last.line.bbox, line.line.bbox)
                    {
                        return Some((gap, i));
                    }
                }
                None
            }).min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, i)) = best {
                groups[i].push(line);
                continue;
            }
        }
        groups.push(vec![line]);
    }
    let mut orig_bottoms: Vec<f32> = Vec::with_capacity(groups.len());
    let mut paragraphs: Vec<ParagraphBlock> = groups.into_iter().enumerate().map(|(id, lines)| {
        let dc_rect = lines.first().and_then(|f| f.drop_cap_rect);
        let mut p = make_paragraph(id as u32, lines.into_iter().map(|l| l.line).collect(), img);
        let orig_bottom = p.source_bbox.bottom();
        orig_bottoms.push(orig_bottom);
        if let Some(dc_r) = dc_rect {
            let x = p.source_bbox.x.min(dc_r.x);
            let y = p.source_bbox.y.min(dc_r.y);
            let right = p.source_bbox.right().max(dc_r.right());
            let bottom = p.source_bbox.bottom().max(dc_r.bottom());
            p.source_bbox = RectF { x, y, w: right - x, h: bottom - y };
            p.render_bbox = p.source_bbox;
            p.style.drop_cap_rect = Some(dc_r);
            p.style.align = TextAlign::Left;
            p.style.align_explicit_center = false;
            p.style.keep_top = false;
        }
        p
    }).collect();

    let boxes: Vec<RectF> = paragraphs.iter().map(|p| p.source_bbox).collect();
    for i in 0..paragraphs.len() {
        if paragraphs[i].style.drop_cap_rect.is_none() {
            continue;
        }
        let r = paragraphs[i].source_bbox;
        let orig_b = orig_bottoms[i];
        let mut max_bottom = r.bottom();
        for (j, &other) in boxes.iter().enumerate() {
            if j == i || overlap(r, other) <= 0.0 {
                continue;
            }
            if other.y >= orig_b - 2.0 && other.y < max_bottom {
                max_bottom = max_bottom.min((other.y - 2.0).max(orig_b));
            }
        }
        paragraphs[i].source_bbox.h = (max_bottom - r.y).max(1.0);
        paragraphs[i].render_bbox = paragraphs[i].source_bbox;
    }

    for vl in vertical_lines {
        let id = paragraphs.len() as u32;
        paragraphs.push(make_paragraph(id, vec![vl], img));
    }
    for p in &mut paragraphs {
        detect_missed_drop_cap(p, img);
    }
    sort_paragraphs_xy_cut(&mut paragraphs);
    for (id, p) in paragraphs.iter_mut().enumerate() {
        p.id = id as u32;
    }
    paragraphs
}

/// Detects an editorial drop cap that DBNet missed completely by inspecting the
/// rectangular left-side notch created when lines 0..k (k in 2..=4) are indented
/// relative to the following full-width body lines k..n.
fn detect_missed_drop_cap(p: &mut ParagraphBlock, img: &RgbaImage) {
    if p.style.drop_cap_rect.is_some() || p.style.is_vertical || p.source_lines.len() < 3 {
        return;
    }
    let lines = &p.source_lines;
    let body_h = median_value(lines.iter().map(|l| l.bbox.h).collect()).max(6.0);
    // Find the first transition where lines 0..k share an indented left margin and
    // lines k..n return cleanly to a left-aligned body margin.
    let mut best: Option<(usize, f32, f32)> = None;
    for k in 2..=4.min(lines.len() - 1) {
        let top_min_x = lines[..k].iter().map(|l| l.bbox.x).fold(f32::INFINITY, f32::min);
        let top_max_x = lines[..k].iter().map(|l| l.bbox.x).fold(f32::NEG_INFINITY, f32::max);
        if top_max_x - top_min_x > 0.75 * body_h {
            continue;
        }
        let body_xs: Vec<f32> = lines[k..].iter().map(|l| l.bbox.x).collect();
        let body_x = median_value(body_xs.clone());
        let body_spread = body_xs.iter().map(|&x| (x - body_x).abs()).fold(0.0_f32, f32::max);
        if body_spread > 0.65 * body_h {
            continue;
        }
        let gap_w = top_min_x - body_x;
        if (0.9 * body_h..=4.5 * body_h).contains(&gap_w) {
            best = Some((k, body_x, top_min_x));
            break;
        }
    }
    let Some((k, body_x, top_x)) = best else {
        return;
    };
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        return;
    }
    let nx0 = (body_x - 0.30 * body_h).floor().max(0.0) as u32;
    let ny0 = (lines[0].bbox.y - 0.30 * body_h).floor().max(0.0) as u32;
    let nx1 = ((top_x - 2.0).ceil().max(0.0) as u32).min(w);
    let ny1 = ((lines[k - 1].bbox.bottom() + 0.30 * body_h).ceil().max(0.0) as u32).min(h);
    if nx1 <= nx0 + 4 || ny1 <= ny0 + 8 {
        return;
    }
    // Sample notch border pixels to estimate local paper/surface background color.
    let mut ring = Vec::new();
    for x in nx0..nx1 {
        ring.push(img[(x, ny0)].0);
        ring.push(img[(x, ny1 - 1)].0);
    }
    for y in ny0..ny1 {
        ring.push(img[(nx0, y)].0);
    }
    if ring.is_empty() {
        return;
    }
    let mut rs: Vec<u8> = ring.iter().map(|c| c[0]).collect();
    let mut gs: Vec<u8> = ring.iter().map(|c| c[1]).collect();
    let mut bs: Vec<u8> = ring.iter().map(|c| c[2]).collect();
    rs.sort_unstable();
    gs.sort_unstable();
    bs.sort_unstable();
    let mid = ring.len() / 2;
    let bg = [rs[mid], gs[mid], bs[mid]];

    let mut min_ix = u32::MAX;
    let mut max_ix = 0u32;
    let mut min_iy = u32::MAX;
    let mut max_iy = 0u32;
    let mut ink_cnt = 0usize;
    for y in ny0..ny1 {
        for x in nx0..nx1 {
            let c = img[(x, y)].0;
            let dr = c[0].abs_diff(bg[0]) as u32;
            let dg = c[1].abs_diff(bg[1]) as u32;
            let db = c[2].abs_diff(bg[2]) as u32;
            if dr + dg + db > 90 {
                min_ix = min_ix.min(x);
                max_ix = max_ix.max(x);
                min_iy = min_iy.min(y);
                max_iy = max_iy.max(y);
                ink_cnt += 1;
            }
        }
    }
    if ink_cnt == 0 {
        return;
    }
    let ink_w = (max_ix - min_ix + 1) as f32;
    let ink_h = (max_iy - min_iy + 1) as f32;
    let min_ink = ((body_h * body_h) * 0.12).max(24.0) as usize;
    if ink_h < 1.55 * body_h || ink_w < 0.35 * body_h || ink_w > 3.8 * body_h || ink_cnt < min_ink {
        return;
    }
    let pad = 2.0;
    let dc_x = (min_ix as f32 - pad).max(0.0);
    let dc_y = (min_iy as f32 - pad).max(0.0);
    let dc_r = (max_ix as f32 + 1.0 + pad).min(top_x - 1.0).min(w as f32);
    let dc_b = (max_iy as f32 + 1.0 + pad).min(lines[k].bbox.y - 1.0).min(h as f32);
    if dc_r <= dc_x || dc_b <= dc_y {
        return;
    }
    let dc_rect = RectF { x: dc_x, y: dc_y, w: dc_r - dc_x, h: dc_b - dc_y };
    let ux = p.source_bbox.x.min(dc_rect.x);
    let uy = p.source_bbox.y.min(dc_rect.y);
    let ur = p.source_bbox.right().max(dc_rect.right());
    let ub = p.source_bbox.bottom().max(dc_rect.bottom());
    p.source_bbox = RectF { x: ux, y: uy, w: ur - ux, h: ub - uy };
    p.render_bbox = p.source_bbox;
    p.style.drop_cap_rect = Some(dc_rect);
    p.style.align = TextAlign::Left;
    p.style.align_explicit_center = false;
    p.style.keep_top = false;
}

fn find_para_vertical_cut(items: &[ParagraphBlock]) -> Option<f32> {
    if items.len() < 2 {
        return None;
    }
    let mut intervals: Vec<(f32, f32)> = items
        .iter()
        .map(|p| (p.source_bbox.x, p.source_bbox.right()))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut max_end = intervals[0].1;
    let mut best: Option<(f32, f32)> = None;
    for &(s, e) in &intervals[1..] {
        let gap = s - max_end;
        if gap >= 8.0 && best.is_none_or(|(bg, _)| gap > bg) {
            best = Some((gap, (max_end + s) * 0.5));
        }
        max_end = max_end.max(e);
    }
    best.map(|(_, mid)| mid)
}

fn find_para_horizontal_cut(items: &[ParagraphBlock]) -> Option<f32> {
    if items.len() < 2 {
        return None;
    }
    let mut intervals: Vec<(f32, f32)> = items
        .iter()
        .map(|p| (p.source_bbox.y, p.source_bbox.bottom()))
        .collect();
    intervals.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    let mut max_end = intervals[0].1;
    let mut first_cut: Option<f32> = None;
    let mut best_unlock: Option<(usize, f32)> = None;
    for &(s, e) in &intervals[1..] {
        let gap = s - max_end;
        if gap >= 4.0 {
            let mid = (max_end + s) * 0.5;
            if first_cut.is_none() {
                first_cut = Some(mid);
            }
            // Prefer the horizontal cut that peels off a small cross-column bridge
            // (top banner or bottom footnote) so the LARGEST remaining partition
            // unlocks a vertical column cut without slicing headings away from bodies.
            let (top, bottom): (Vec<_>, Vec<_>) = items
                .iter()
                .cloned()
                .partition(|p| p.source_bbox.bottom() <= mid);
            if !top.is_empty() && !bottom.is_empty() {
                let mut unlocked = 0usize;
                if find_para_vertical_cut(&top).is_some() {
                    unlocked = unlocked.max(top.len());
                }
                if find_para_vertical_cut(&bottom).is_some() {
                    unlocked = unlocked.max(bottom.len());
                }
                if unlocked > 0 && best_unlock.is_none_or(|(bl, _)| unlocked > bl) {
                    best_unlock = Some((unlocked, mid));
                }
            }
        }
        max_end = max_end.max(e);
    }
    best_unlock.map(|(_, m)| m).or(first_cut)
}

/// Deterministic recursive XY-Cut for clustered paragraphs so `regions=0` / cloud-OCR
/// multi-column layouts preserve reading order: full-width banner first, then col 1..N.
fn sort_paragraphs_xy_cut(items: &mut [ParagraphBlock]) {
    if items.len() <= 1 {
        return;
    }
    if let Some(mid_x) = find_para_vertical_cut(items) {
        let (mut left, mut right): (Vec<_>, Vec<_>) = items
            .iter()
            .cloned()
            .partition(|p| p.source_bbox.right() <= mid_x);
        if !left.is_empty() && !right.is_empty() {
            sort_paragraphs_xy_cut(&mut left);
            sort_paragraphs_xy_cut(&mut right);
            left.extend(right);
            items.clone_from_slice(&left);
            return;
        }
    }
    if let Some(mid_y) = find_para_horizontal_cut(items) {
        let (mut top, mut bottom): (Vec<_>, Vec<_>) = items
            .iter()
            .cloned()
            .partition(|p| p.source_bbox.bottom() <= mid_y);
        if !top.is_empty() && !bottom.is_empty() {
            sort_paragraphs_xy_cut(&mut top);
            sort_paragraphs_xy_cut(&mut bottom);
            top.extend(bottom);
            items.clone_from_slice(&top);
            return;
        }
    }
    items.sort_by(|a, b| {
        a.source_bbox
            .y
            .total_cmp(&b.source_bbox.y)
            .then_with(|| a.source_bbox.x.total_cmp(&b.source_bbox.x))
    });
}

pub fn paragraph_from_region(lines: Vec<OcrLine>, img: &RgbaImage) -> Option<ParagraphBlock> {
    paragraph_from_region_with_line_height(lines, None, img)
}

/// Returns true if `lines` clearly span a multi-row vertical column gutter,
/// signaling that an enclosing layout box (e.g. a `table` or wide text box)
/// should be subdivided by geometric clustering rather than treated as 1 paragraph.
pub fn has_internal_column_gutter(lines: &[OcrLine]) -> bool {
    if lines.len() < 2 {
        return false;
    }
    let median_h = median_value(lines.iter().map(|l| l.bbox.h).collect()).max(4.0);
    let bands = group_into_bands(lines.to_vec());
    !find_column_gutters(&bands, median_h).is_empty()
}

/// Returns true if a DocLayout region is structurally coherent enough to trust
/// as a single paragraph (no internal column gutter, no multi-bullet list fusion,
/// no extreme font-size jump, and no large vertical pitch gap).
pub fn is_region_structurally_coherent(lines: &[OcrLine]) -> bool {
    if lines.len() <= 1 {
        return true;
    }
    if has_internal_column_gutter(lines) {
        return false;
    }
    // Reject regions fusing multiple distinct list items (e.g. Amazon bullet points).
    let list_count = lines
        .iter()
        .filter(|l| is_hard_list_prefix(&l.text))
        .count();
    if list_count >= 2 {
        return false;
    }
    // Reject regions with extreme vertical pitch gap or mixed heading+body sizes
    // (unless the oversized glyph is a single drop-cap initial letter).
    let mut sorted = lines.to_vec();
    sorted.sort_by(|a, b| a.bbox.y.total_cmp(&b.bbox.y).then(a.bbox.x.total_cmp(&b.bbox.x)));
    let body_hs: Vec<f32> = sorted
        .iter()
        .filter(|l| !is_vertical_line(l) && l.text.trim().chars().count() >= 2)
        .map(|l| l.bbox.h)
        .collect();
    if !body_hs.is_empty() {
        let med_h = median_value(body_hs).max(4.0);
        let max_body_h = sorted
            .iter()
            .filter(|l| !is_vertical_line(l) && l.text.trim().chars().count() >= 2)
            .map(|l| l.bbox.h)
            .fold(0.0_f32, f32::max);
        let min_body_h = sorted
            .iter()
            .filter(|l| !is_vertical_line(l) && l.text.trim().chars().count() >= 2)
            .map(|l| l.bbox.h)
            .fold(f32::INFINITY, f32::min);
        if min_body_h > 0. && max_body_h / min_body_h > 1.75 {
            return false;
        }
        for pair in sorted.windows(2) {
            if is_vertical_line(&pair[0]) || is_vertical_line(&pair[1]) {
                continue;
            }
            let gap = pair[1].bbox.y - pair[0].bbox.bottom();
            if gap > med_h * 1.95 && overlap(pair[0].bbox, pair[1].bbox) > 0. {
                return false;
            }
        }
    }
    true
}

pub fn paragraph_from_region_with_line_height(
    mut lines: Vec<OcrLine>,
    line_height: Option<f32>,
    img: &RgbaImage,
) -> Option<ParagraphBlock> {
    sanitize_lines(&mut lines, img);
    if lines.is_empty() {
        return None;
    }
    // Absorb drop caps before merging fragments so oversized initials never inflate median_h.
    let drop_caps = absorb_drop_caps(&mut lines);
    let mut dc_per_line: Vec<Option<RectF>> = vec![None; lines.len()];
    for (idx, dc_r) in drop_caps {
        dc_per_line[idx] = Some(dc_r);
    }
    // Merge same-baseline OCR fragments that do not cross a column gutter (fixes A2).
    let mut logical = build_logical_lines(lines, &dc_per_line, Some(img));
    sort_logical_lines_reading_order(&mut logical);
    let drop_cap_rect = logical.iter().find_map(|l| l.drop_cap_rect);
    let lines: Vec<OcrLine> = logical.into_iter().map(|l| l.line).collect();
    let mut block = make_paragraph_with_hint(0, lines, line_height, img);
    if let Some(dc_r) = drop_cap_rect {
        let x = block.source_bbox.x.min(dc_r.x);
        let y = block.source_bbox.y.min(dc_r.y);
        let right = block.source_bbox.right().max(dc_r.right());
        let bottom = block.source_bbox.bottom().max(dc_r.bottom());
        block.source_bbox = RectF { x, y, w: right - x, h: bottom - y };
        block.render_bbox = block.source_bbox;
        block.style.drop_cap_rect = Some(dc_r);
        block.style.align = TextAlign::Left;
        block.style.align_explicit_center = false;
        block.style.keep_top = false;
    } else {
        detect_missed_drop_cap(&mut block, img);
    }
    Some(block)
}

fn median_value(mut values: Vec<f32>) -> f32 {
    let n = values.len();
    if n == 0 { return 0.; }
    values.sort_by(f32::total_cmp);
    (values[n / 2] + values[(n - 1) / 2]) * 0.5
}

// Both entry points supply nonempty lines in reading order.
fn make_paragraph(id: u32, lines: Vec<OcrLine>, img: &RgbaImage) -> ParagraphBlock {
    make_paragraph_with_hint(id, lines, None, img)
}

/// Balanced check for inline bold heading prefix (e.g. "Instant Itch Relief: Stop..."
/// or "【核心优势】使用本地识别模型可显著加快速度").
/// Allows both single-line and multi-line label/heading paragraphs while rejecting URLs,
/// timestamps, citation brackets `[1]`, and mid-sentence colons in lowercase prose.
fn has_strong_bold_prefix(text: &str) -> bool {
    let trimmed = text.trim_start();
    if let Some(end) = bracket_prefix_end(trimmed) {
        let body = trimmed[end..].trim();
        return body.chars().count() >= 3;
    }
    if !has_heading_prefix(trimmed) {
        return false;
    }
    let Some((colon_idx, colon_ch)) = find_heading_colon(trimmed) else {
        return false;
    };
    let prefix = trimmed[..colon_idx].trim();
    let body = trimmed[colon_idx + colon_ch.len_utf8()..].trim();
    let p_chars = prefix.chars().count();
    let b_chars = body.chars().count();
    let has_cjk = prefix.chars().any(is_cjk_char);
    if has_cjk {
        p_chars >= 2 && b_chars >= 4
    } else {
        let words = prefix.split_whitespace().count();
        words >= 1 && p_chars >= 2 && b_chars >= 8
    }
}

/// True when the pixels strictly inside `[line_bbox.x, gutter_right]` form an isolated
/// small bullet glyph rather than a full-height word token (such as code keyword `pub`).
fn has_small_inline_bullet(img: &RgbaImage, line_bbox: RectF, gutter_right: f32) -> bool {
    let x0 = line_bbox.x.floor().max(0.0) as u32;
    let x1 = gutter_right.ceil().clamp(0.0, img.width() as f32) as u32;
    let y0 = line_bbox.y.floor().max(0.0) as u32;
    let y1 = line_bbox.bottom().ceil().clamp(0.0, img.height() as f32) as u32;
    if x1 <= x0 + 1 || y1 <= y0 + 1 {
        return false;
    }
    let mut lumas = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
    for y in y0..y1 {
        for x in x0..x1 {
            let [r, g, b, _] = img[(x, y)].0;
            lumas.push((r as f32 + 2.0 * g as f32 + b as f32) * 0.25);
        }
    }
    if lumas.is_empty() {
        return false;
    }
    let mut sorted = lumas.clone();
    sorted.sort_by(f32::total_cmp);
    let bg = sorted[sorted.len() / 2];
    let w = (x1 - x0) as usize;
    let mut ink = 0u32;
    let (mut min_x, mut max_x, mut min_y, mut max_y) = (u32::MAX, 0u32, u32::MAX, 0u32);
    for (idx, &l) in lumas.iter().enumerate() {
        if (l - bg).abs() > 45.0 {
            let x = x0 + (idx % w) as u32;
            let y = y0 + (idx / w) as u32;
            ink += 1;
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    if ink < 4 {
        return false;
    }
    let ink_w = (max_x - min_x + 1) as f32;
    let ink_h = (max_y - min_y + 1) as f32;
    ink_h <= 0.58 * line_bbox.h && ink_w <= 0.75 * line_bbox.h && (ink as f32) <= 0.45 * lumas.len() as f32
}

fn make_paragraph_with_hint(
    id: u32,
    lines: Vec<OcrLine>,
    line_height_hint: Option<f32>,
    img: &RgbaImage,
) -> ParagraphBlock {
    let bbox = lines
        .iter()
        .map(|l| l.bbox)
        .reduce(|a, b| {
            let x = a.x.min(b.x);
            let y = a.y.min(b.y);
            RectF {
                x,
                y,
                w: a.right().max(b.right()) - x,
                h: a.bottom().max(b.bottom()) - y,
            }
        }).unwrap();
    let is_vertical = lines.len() == 1 && is_vertical_line(&lines[0]);
    let mut median_h = if is_vertical {
        lines[0].bbox.w.max(4.0)
    } else {
        median_value(lines.iter().map(|l| l.bbox.h).collect())
    };
    let mut source_line_pitch = if is_vertical {
        0.
    } else {
        median_value(lines.windows(2)
            .map(|w| w[1].bbox.center_y() - w[0].bbox.center_y())
            .filter(|&d| d > 0.45 * median_h && d <= 2.5 * median_h)
            .collect())
    };
    // Integrated OCR+translation APIs (e.g. Youdao) often return a single paragraph box
    // with `lines` empty plus a `lineheight` hint. Recover real line height & pitch from it.
    if !is_vertical
        && source_line_pitch <= 0.
        && lines.len() == 1
        && let Some(lh) = line_height_hint.filter(|v| v.is_finite() && *v > 4.0)
        && bbox.h > lh * 1.55
    {
        median_h = lh;
        let est_rows = (bbox.h / lh).round().max(2.0);
        source_line_pitch = (bbox.h / est_rows).clamp(lh, lh * 1.85);
    }
    let first = &lines[0];
    let first_has_hard_list = is_hard_list_prefix(&first.text);
    let keep_top = first_has_hard_list
        || first.text.trim_start().starts_with('【')
        || first.bbox.x - bbox.x > 0.45 * median_h
        || has_left_bullet(img, first.bbox, median_h);
    // DBNet ink-tight boxes (e.g. h=17px on 24px CSS line-height) are ~25% shorter than
    // cloud OCR's CSS lineheight. Smoothly ramp down from 1.40x..1.55x to eliminate
    // the step-function font-size cliff (31.0px vs 31.1px on 20px lines) while keeping
    // wide-pitch prose (>= 1.55x, e.g. 32px on 20px) anchored to `median_h`.
    let effective_h = if is_vertical {
        median_h * 1.15
    } else if median_h > 0.0 && source_line_pitch > median_h * 1.15 && source_line_pitch < median_h * 1.55 {
        let boosted = median_h.max(source_line_pitch * 0.82);
        let ratio = source_line_pitch / median_h;
        if ratio <= 1.40 {
            boosted
        } else {
            let t = ((1.55 - ratio) / (1.55 - 1.40)).clamp(0.0, 1.0);
            median_h + (boosted - median_h) * t
        }
    } else {
        median_h
    };
    let orig_font_size = effective_h * 0.68;
    let align = if is_vertical {
        TextAlign::Left
    } else {
        detect_alignment(&lines, median_h)
    };
    let align_explicit_center = align == TextAlign::Center;
    let full_src_clean = join_lines_smart(&lines);
    let source_clean = full_src_clean
        .trim_start()
        .trim_start_matches(|c: char| matches!(c, '•' | '·' | '・' | '●' | '○' | '▪' | '▸' | '◆' | '■' | '□' | '-' | '–' | '—' | '*' | '✓' | '✔' | '☑' | '➤' | '→'))
        .trim_start();
    let is_heading = !is_vertical && is_explicit_heading_line(source_clean);
    let bold_prefix = !is_heading && !is_vertical && has_strong_bold_prefix(source_clean);
    let mut block = ParagraphBlock {
        id,
        source_bbox: bbox,
        render_bbox: bbox,
        source_text: full_src_clean,
        source_lines: lines,
        translated_text: String::new(),
        glyph_hitboxes: vec![],
        style: ParagraphStyle {
            align,
            orig_font_size,
            source_line_pitch,
            keep_top,
            is_heading,
            bold_prefix,
            align_explicit_center,
            is_vertical,
            ..Default::default()
        },
    };
    // Only preserve a hanging bullet gutter when line 0 either carries a genuine hard
    // list marker OR contains an isolated small bullet glyph inside `[first.x, x]`
    // (never full-height words like code token `pub` or title initials `"Bu"`/`"D"`!).
    if let Some(x) = hanging_indent(&block) {
        let first = block.source_lines[0].bbox;
        let hard_marker = is_hard_list_prefix(&block.source_lines[0].text);
        let inline_bullet = has_small_inline_bullet(img, first, x);
        if hard_marker || inline_bullet {
            block.style.keep_top = true;
            block.style.align = TextAlign::Left;
            block.style.align_explicit_center = false;
        }
    }
    block
}

fn hanging_indent(p: &ParagraphBlock) -> Option<f32> {
    let (first, rest) = p.source_lines.split_first()?;
    let x = rest.iter().map(|l| l.bbox.x).reduce(f32::min)?;
    let indent = (x - first.bbox.x) / first.bbox.h;
    ((0.45..=2.2).contains(&indent) && x < first.bbox.right()).then_some(x)
}

// Reserve the same gutter during inpainting, wrapping and hit testing.
// Only reserve when `make_paragraph_with_hint` confirmed a real bullet gutter
// (`keep_top == true`) on a left-aligned block (NEVER for indented code like `pub fn ...`
// or centered/right-aligned titles), and drop it if translation emits its own HARD bullet prefix.
fn preserved_gutter(p: &ParagraphBlock) -> Option<f32> {
    if !p.style.keep_top || p.style.align != TextAlign::Left { return None; }
    if is_hard_list_prefix(&p.translated_text) { return None; }
    hanging_indent(p)
}

/// True when `analyze_and_inpaint` (which runs before translation) preserved a
/// hanging left bullet gutter on line 1, so any duplicate bullet prefix emitted
/// by OCR/translation should be stripped before rasterizing.
pub fn has_preserved_hanging_bullet(p: &ParagraphBlock) -> bool {
    p.style.keep_top && p.style.align == TextAlign::Left && hanging_indent(p).is_some()
}

pub fn render_session(original: Arc<RgbaImage>, mut paragraphs: Vec<ParagraphBlock>,
    fonts: &mut FontSystem, cache: &mut SwashCache) -> TranslationOverlaySession {
    // Preserve the original pixels when a translation provider returns no text.
    let base = paint::paint_blocks(&original, &mut paragraphs, true);
    let rendered = layout_and_rasterize(&base,&mut paragraphs,fonts,cache);
    TranslationOverlaySession {
        image_width:original.width(), image_height:original.height(), dpi_scale:1.,
        original_image:original, inpainted_image:Arc::new(base), rendered_image:Arc::new(rendered),
        paragraphs, view_mode:OverlayViewMode::Translated, selection:None,
    }
}

pub fn hit_test_boxes(boxes: &[CharHitBox], x: f32, y: f32) -> Option<usize> {
    boxes.iter().position(|h| h.rect.contains(x, y))
}

pub fn hit_test(p: &ParagraphBlock, x: f32, y: f32) -> Option<usize> {
    hit_test_boxes(&p.glyph_hitboxes, x, y)
}

/// Finds the glyph hitbox under `(x, y)`, or the nearest glyph across all paragraphs
/// using caller-provided per-paragraph hitboxes (works for both translated & original text).
pub fn hit_test_nearest_by<'a>(
    paragraphs: &'a [ParagraphBlock],
    boxes_for: impl Fn(usize, &'a ParagraphBlock) -> &'a [CharHitBox],
    x: f32,
    y: f32,
) -> Option<(u32, usize)> {
    for (pi, p) in paragraphs.iter().enumerate() {
        if let Some(i) = hit_test_boxes(boxes_for(pi, p), x, y) {
            return Some((p.id, i));
        }
    }
    let mut best: Option<(u32, usize, f32)> = None;
    for (pi, p) in paragraphs.iter().enumerate() {
        for (i, h) in boxes_for(pi, p).iter().enumerate() {
            let cx = h.rect.x + h.rect.w * 0.5;
            let cy = h.rect.y + h.rect.h * 0.5;
            let dx = x - cx;
            let dy = y - cy;
            let d2 = dx * dx + (dy * 1.6) * (dy * 1.6);
            if best.is_none_or(|(_, _, b)| d2 < b) {
                best = Some((p.id, i, d2));
            }
        }
    }
    best.map(|(pid, idx, _)| (pid, idx))
}

pub fn hit_test_nearest(paragraphs: &[ParagraphBlock], x: f32, y: f32) -> Option<(u32, usize)> {
    hit_test_nearest_by(paragraphs, |_, p| &p.glyph_hitboxes, x, y)
}

/// Returns inclusive `(paragraph_vec_index, start_char_idx, end_char_idx)` spans in reading order
/// for a single- or multi-paragraph selection (supports forward and reverse dragging).
pub fn selected_ranges_by<'a>(
    paragraphs: &'a [ParagraphBlock],
    boxes_for: impl Fn(usize, &'a ParagraphBlock) -> &'a [CharHitBox],
    s: &TextSelection,
) -> Vec<(usize, usize, usize)> {
    let Some(sp) = paragraphs.iter().position(|p| p.id == s.start_para_id) else {
        return Vec::new();
    };
    let Some(ep) = paragraphs.iter().position(|p| p.id == s.end_para_id) else {
        return Vec::new();
    };
    let ((p0, c0), (p1, c1)) = if (sp, s.start_char_idx) <= (ep, s.end_char_idx) {
        ((sp, s.start_char_idx), (ep, s.end_char_idx))
    } else {
        ((ep, s.end_char_idx), (sp, s.start_char_idx))
    };
    let mut out = Vec::with_capacity(p1 - p0 + 1);
    for pi in p0..=p1 {
        let len = boxes_for(pi, &paragraphs[pi]).len();
        if len == 0 {
            continue;
        }
        let lo = if pi == p0 { c0.min(len - 1) } else { 0 };
        let hi = if pi == p1 { c1.min(len - 1) } else { len - 1 };
        if lo <= hi {
            out.push((pi, lo, hi));
        }
    }
    out
}

pub fn selected_ranges(
    paragraphs: &[ParagraphBlock],
    s: &TextSelection,
) -> Vec<(usize, usize, usize)> {
    selected_ranges_by(paragraphs, |_, p| &p.glyph_hitboxes, s)
}

/// Slices selected text across one or more paragraphs using custom hitboxes & text accessor.
pub fn slice_selected_by<'a>(
    paragraphs: &'a [ParagraphBlock],
    boxes_for: impl Fn(usize, &'a ParagraphBlock) -> &'a [CharHitBox],
    text_for: impl Fn(&'a ParagraphBlock) -> &'a str,
    s: &TextSelection,
) -> Option<String> {
    let ranges = selected_ranges_by(paragraphs, &boxes_for, s);
    let mut parts = Vec::with_capacity(ranges.len());
    for (pi, lo, hi) in ranges {
        let p = &paragraphs[pi];
        let boxes = boxes_for(pi, p);
        let start = boxes.get(lo)?.byte_range.start;
        let end = boxes.get(hi)?.byte_range.end;
        if let Some(chunk) = text_for(p).get(start..end)
            && !chunk.is_empty()
        {
            parts.push(chunk);
        }
    }
    (!parts.is_empty()).then(|| parts.join("\n"))
}

/// Both endpoints are inclusive indices in logical reading order (single-paragraph helper).
pub fn slice_selected_text<'a>(p: &'a ParagraphBlock, s: &TextSelection) -> Option<&'a str> {
    if p.id != s.start_para_id || p.id != s.end_para_id {
        return None;
    }
    let (a,b) = (s.start_char_idx,s.end_char_idx);
    let start = p.glyph_hitboxes.get(a.min(b))?.byte_range.start;
    let end = p.glyph_hitboxes.get(a.max(b))?.byte_range.end;
    p.translated_text.get(start..end)
}

/// Slices selected text across one or more paragraphs in logical reading order,
/// joining distinct paragraphs with `\n`.
pub fn slice_selected_paragraphs(
    paragraphs: &[ParagraphBlock],
    s: &TextSelection,
) -> Option<String> {
    slice_selected_by(paragraphs, |_, p| &p.glyph_hitboxes, |p| &p.translated_text, s)
}

#[cfg(test)]
mod tests;
