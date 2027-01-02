use super::*;
use cosmic_text::{Attrs, Buffer, Color, Family, Metrics, Shaping, SwashContent, Weight, Wrap};
use image::{Pixel, Rgba};
use unicode_segmentation::UnicodeSegmentation;

static MASK_ALPHA: LazyLock<[u8; 256]> = LazyLock::new(|| {
    std::array::from_fn(|i| ((i as f32 / 255.).powf(0.90) * 255.).round() as u8)
});

/// Common two-character Chinese words that must not be split across lines when a cleaner break exists.
const CJK_KEEP_TOGETHER: &[&str] = &[
    "设计", "无需", "夜晚", "功能", "系统", "设置", "支持", "安装", "管理", "显示",
    "识别", "翻译", "专业", "阅读", "安全", "隐私", "平衡", "温度", "亮度", "眼睛",
    "疲劳", "控制", "灯光", "模式", "使用", "开始", "完成", "版本", "标题", "正文",
    "空间", "结构", "习惯", "中断", "硬件", "加速", "缩放", "历史", "记录", "默认",
    "保存", "目录", "按钮", "弹窗", "窗口", "截图", "贴图", "文字", "语言", "字体",
    "背景", "对比", "清晰", "柔和", "舒适", "宁静", "便携", "拆卸", "防水", "节能",
    "照明", "暗角", "调光", "无级", "定制", "发光", "可调", "夜奶", "喂奶", "触摸", "颜色", "环境", "自动", "手动", "局部", "全局",
    "内容", "范围", "规则", "问题", "方案", "效果", "优化", "测试", "验证", "报告",
    "数据", "用户", "隐私", "声明", "法律", "规范", "原则", "标准", "体验", "界面",
];

fn is_head_forbidden_punct(c: char) -> bool {
    matches!(
        c,
        '。' | '，' | '、' | '；' | '：' | '！' | '？' | '）' | '》' | '】' | '」' | '』'
            | '”' | '’' | '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '%' | '‰' | '°'
    )
}

fn is_tail_forbidden_punct(c: char) -> bool {
    matches!(c, '（' | '《' | '【' | '「' | '『' | '“' | '‘' | '(' | '[' | '{')
}

fn is_rtl_char(c: char) -> bool {
    matches!(
        c as u32,
        0x0590..=0x08FF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFF
    )
}

fn is_rtl_text(text: &str) -> bool {
    let mut rtl = 0usize;
    let mut ltr = 0usize;
    for c in text.chars() {
        if is_rtl_char(c) {
            rtl += 1;
        } else if c.is_alphabetic() || is_cjk_char(c) {
            ltr += 1;
        }
    }
    rtl > 0 && rtl >= ltr
}

fn effective_align(p: &ParagraphBlock) -> TextAlign {
    if p.style.align_explicit_center {
        return TextAlign::Center;
    }
    if is_rtl_text(&p.translated_text) {
        return TextAlign::Right;
    }
    if is_rtl_text(&p.source_text) && !is_rtl_text(&p.translated_text) {
        return TextAlign::Left;
    }
    p.style.align
}

/// Resolves an explicit high-quality installed CJK serif/mono font family, bypassing
/// `cosmic-text 0.15`'s `//TODO: abstract style` fallback where `Family::Serif` silently
/// falls back to sans-serif for `Script::Han`.
fn resolve_font_family(fonts: &FontSystem, class: FontClass, size: f32) -> Option<&'static str> {
    match class {
        FontClass::Sans => None,
        FontClass::Serif => {
            // Avoid jagged/thin small serif glyphs (especially CJK Mincho/SimSun below 15px).
            if size < 15.0 {
                return None;
            }
            const CANDIDATES: &[&str] = &[
                "Noto Serif CJK SC",
                "Source Han Serif SC",
                "Songti SC",
                "STZhongsong",
                "STSong",
                "Noto Serif SC",
                "Noto Serif CJK TC",
                "Noto Serif CJK JP",
                "AR PL UMing CN",
            ];
            CANDIDATES.iter().copied().find(|name| {
                fonts.db().faces().any(|f| {
                    f.families.iter().any(|(fam, _)| fam.eq_ignore_ascii_case(name))
                })
            })
        }
        FontClass::Mono => {
            const CANDIDATES: &[&str] = &[
                "Maple Mono NF CN",
                "Noto Sans Mono CJK SC",
                "JetBrains Mono",
                "Cascadia Mono",
                "Adwaita Mono",
                "DejaVu Sans Mono",
                "Consolas",
            ];
            CANDIDATES.iter().copied().find(|name| {
                fonts.db().faces().any(|f| {
                    f.families.iter().any(|(fam, _)| fam.eq_ignore_ascii_case(name))
                })
            })
        }
    }
}

fn base_attrs(fonts: &FontSystem, p: &ParagraphBlock, size: f32, weight: Weight) -> Attrs<'static> {
    let mut attrs = Attrs::new().weight(weight);
    if let Some(name) = resolve_font_family(fonts, p.style.font_class, size) {
        attrs = attrs.family(Family::Name(name));
    }
    attrs
}

/// Finds the byte end of a translated inline heading prefix:
/// - Leading bracket tags (`【核心优势】`, `[提示]`, `「注意」`, with optional trailing `：`/`:`)
/// - Colon prefixes (`即时止痒：`, `双倍价值包（2x20g）：`)
pub(super) fn translated_bold_prefix_end(text: &str) -> Option<usize> {
    if let Some(end) = super::bracket_prefix_end(text)
        && text[end..].trim().chars().count() >= 3
    {
        return Some(end);
    }
    let (idx, ch) = super::find_heading_colon(text)?;
    let prefix = text[..idx].trim();
    let end = idx + ch.len_utf8();
    let body = text[end..].trim();
    let p_len = prefix.chars().count();
    let b_len = body.chars().count();
    if p_len == 0 || b_len < 3 {
        return None;
    }
    if prefix.chars().any(|c| matches!(c, '。' | '！' | '？' | '.' | '!' | '?' | '\n')) {
        return None;
    }
    Some(end)
}

/// Fallback check for explicit CJK bracketed heading tags (`【...】` / `「...」` / `『...』`)
/// directly in the translated text, recovering bolding when source OCR misreads a bracket.
fn translated_explicit_bracket_end(text: &str) -> Option<usize> {
    let first = text.trim_start().chars().next()?;
    if !matches!(first, '【' | '「' | '『') {
        return None;
    }
    let end = super::bracket_prefix_end(text)?;
    (text[end..].trim().chars().count() >= 3).then_some(end)
}

fn measure_line_width(fonts: &mut FontSystem, text: &str, attrs: &Attrs<'_>, size: f32, lh: f32) -> f32 {
    let mut b = Buffer::new(fonts, Metrics::new(size, lh));
    b.set_wrap(fonts, Wrap::None);
    b.set_text(fonts, text, attrs, Shaping::Advanced, None);
    b.shape_until_scroll(fonts, false);
    b.layout_runs().map(|r| r.line_w).fold(0.0_f32, f32::max)
}

fn split_breaks_cjk_word(left: &str, right: &str) -> bool {
    let Some(lc) = left.chars().last() else { return false };
    let Some(rc) = right.chars().next() else { return false };
    if !is_cjk_char(lc) || !is_cjk_char(rc) {
        return false;
    }
    let mut pair = String::with_capacity(lc.len_utf8() + rc.len_utf8());
    pair.push(lc);
    pair.push(rc);
    CJK_KEEP_TOGETHER.iter().any(|&w| w == pair)
}

/// Balanced 2-line split for short display headings (CSS `text-wrap: balance` equivalent).
/// Minimizes width imbalance while penalizing mid-word splits, orphan characters, and kinsoku errors.
/// Returns `(display_text, disp_to_orig_byte_map)` so selection hitboxes map 1:1 back to `text`
/// even when whitespace around the split point is replaced by `\n`.
fn balance_heading_two_lines(
    fonts: &mut FontSystem,
    text: &str,
    width: f32,
    attrs: &Attrs<'_>,
    size: f32,
    lh: f32,
) -> Option<(String, Vec<usize>)> {
    if text.contains('\n') || text.trim().chars().count() < 4 {
        return None;
    }
    let trimmed = text.trim();
    let lead_ws = text.len() - text.trim_start().len();
    let full_w = measure_line_width(fonts, trimmed, attrs, size, lh);
    if full_w <= width + 0.5 || full_w > width * 2.05 {
        return None;
    }
    let has_cjk = trimmed.chars().any(is_no_space_script);
    let mut best: Option<(f32, String, Vec<usize>)> = None;
    for (byte_idx, _) in trimmed.char_indices().skip(1) {
        let left_raw = &trimmed[..byte_idx];
        let right_raw = &trimmed[byte_idx..];
        let left = left_raw.trim_end();
        let right = right_raw.trim_start();
        if left.is_empty() || right.is_empty() {
            continue;
        }
        if !has_cjk {
            let prev_c = left_raw.chars().last().unwrap_or(' ');
            let next_c = right_raw.chars().next().unwrap_or(' ');
            if !prev_c.is_whitespace() && !next_c.is_whitespace() && !matches!(prev_c, '-' | '/' | '—' | '–' | ':' | ',') {
                continue;
            }
        }
        let lc = left.chars().last().unwrap_or(' ');
        let rc = right.chars().next().unwrap_or(' ');
        if is_head_forbidden_punct(rc) || is_tail_forbidden_punct(lc) {
            continue;
        }
        let w1 = measure_line_width(fonts, left, attrs, size, lh);
        let w2 = measure_line_width(fonts, right, attrs, size, lh);
        if w1 > width + 1.0 || w2 > width + 1.0 {
            continue;
        }
        let mut penalty = (w1 - w2).abs();
        let l_chars = left.chars().count();
        let r_chars = right.chars().count();
        if has_cjk && (l_chars <= 2 || r_chars <= 2) {
            penalty += width * 0.45;
        }
        if split_breaks_cjk_word(left, right) {
            penalty += width * 0.35;
        }
        if matches!(lc, '，' | '、' | '：' | '；' | '的' | ',' | ':' | ';') {
            penalty -= width * 0.10;
        }
        if matches!(rc, '和' | '与' | '及' | '或' | '在' | '为') {
            penalty -= width * 0.06;
        }
        if best.as_ref().is_none_or(|(bp, _, _)| penalty < *bp) {
            let left_orig_start = lead_ws;
            let right_orig_start = lead_ws + byte_idx + (right_raw.len() - right.len());
            let mut disp = String::with_capacity(left.len() + 1 + right.len());
            let mut map = Vec::with_capacity(left.len() + 2 + right.len());
            disp.push_str(left);
            for i in 0..left.len() {
                map.push(left_orig_start + i);
            }
            // Synthetic `\n` maps to the start of the right segment in `text`.
            disp.push('\n');
            map.push(right_orig_start);
            disp.push_str(right);
            for i in 0..right.len() {
                map.push(right_orig_start + i);
            }
            map.push(right_orig_start + right.len());
            best = Some((penalty, disp, map));
        }
    }
    best.map(|(_, s, m)| (s, m))
}

/// Applies lightweight CJK kinsoku shori (no leading `。，、` / no trailing `（《【`),
/// protects common 2-char Chinese words from mid-word breaks, and rebalances
/// single- or two-character orphan endings on the final line.
fn polish_cjk_body_breaks(
    fonts: &mut FontSystem,
    text: &str,
    width: f32,
    attrs: &Attrs<'_>,
    size: f32,
    lh: f32,
) -> Option<String> {
    if text.contains('\n') || !text.chars().any(is_no_space_script) {
        return None;
    }
    let mut probe = Buffer::new(fonts, Metrics::new(size, lh));
    probe.set_size(fonts, Some(width), None);
    probe.set_wrap(fonts, Wrap::WordOrGlyph);
    probe.set_text(fonts, text, attrs, Shaping::Advanced, None);
    probe.shape_until_scroll(fonts, false);
    let mut line_slices: Vec<(usize, usize)> = Vec::new();
    for run in probe.layout_runs() {
        let mut s = usize::MAX;
        let mut e = 0usize;
        for g in run.glyphs {
            s = s.min(g.start);
            e = e.max(g.end);
        }
        if s < e && e <= text.len() {
            line_slices.push((s, e));
        }
    }
    if line_slices.len() < 2 {
        return None;
    }
    // Convert contiguous slices into mutable break byte positions.
    let mut breaks: Vec<usize> = line_slices[..line_slices.len() - 1]
        .iter()
        .map(|&(_, e)| e)
        .collect();
    let mut changed = false;

    for bi in 0..breaks.len() {
        let pos = breaks[bi];
        let prev_start = if bi == 0 { 0 } else { breaks[bi - 1] };
        let next_end = if bi + 1 < breaks.len() { breaks[bi + 1] } else { text.len() };
        let left = &text[prev_start..pos];
        let right = &text[pos..next_end];
        if left.chars().count() < 3 || right.is_empty() {
            continue;
        }
        let lc = left.chars().last().unwrap_or(' ');
        let rc = right.chars().next().unwrap_or(' ');
        let should_pull = is_head_forbidden_punct(rc)
            || is_tail_forbidden_punct(lc)
            || split_breaks_cjk_word(left, right);
        if should_pull {
            if let Some((new_pos, _)) = left.char_indices().last() {
                let candidate_pos = prev_start + new_pos;
                if candidate_pos > prev_start && measure_line_width(fonts, &text[candidate_pos..next_end], attrs, size, lh) <= width + 1.0 {
                    breaks[bi] = candidate_pos;
                    changed = true;
                }
            }
        }
    }

    // Rebalance trailing orphan on the final line (<= 2 non-punct CJK chars).
    let last_idx = breaks.len() - 1;
    let pen_start = if last_idx == 0 { 0 } else { breaks[last_idx - 1] };
    let last_pos = breaks[last_idx];
    let last_line = text[last_pos..].trim();
    let last_core_chars = last_line.chars().filter(|c| !c.is_whitespace() && !is_head_forbidden_punct(*c)).count();
    let pen_line = text[pen_start..last_pos].trim();
    if last_core_chars <= 2 && pen_line.chars().count() >= 6 {
        if let Some((rel, _)) = text[pen_start..last_pos].char_indices().rev().nth(1) {
            let candidate_pos = pen_start + rel;
            if candidate_pos > pen_start
                && !split_breaks_cjk_word(&text[pen_start..candidate_pos], &text[candidate_pos..])
                && measure_line_width(fonts, &text[candidate_pos..], attrs, size, lh) <= width + 1.0
            {
                breaks[last_idx] = candidate_pos;
                changed = true;
            }
        }
    }

    if !changed {
        return None;
    }
    let mut out = String::with_capacity(text.len() + breaks.len());
    let mut cur = 0usize;
    for b in breaks {
        if b > cur && b <= text.len() && text.is_char_boundary(b) {
            out.push_str(&text[cur..b]);
            out.push('\n');
            cur = b;
        }
    }
    out.push_str(&text[cur..]);
    Some(out)
}

/// Maps a byte index inside `display` back to the exact byte index inside `orig`,
/// preferring an explicit `byte_map` when whitespace was replaced by `\n`.
fn map_display_to_orig_byte(display: &str, orig: &str, byte_map: &[usize], disp_byte: usize) -> usize {
    if !byte_map.is_empty() {
        return byte_map
            .get(disp_byte)
            .copied()
            .unwrap_or(orig.len())
            .min(orig.len());
    }
    if display.len() == orig.len() && display == orig {
        return disp_byte.min(orig.len());
    }
    let mut oi = 0usize;
    let orig_bytes = orig.as_bytes();
    for (di, ch) in display.char_indices() {
        if di >= disp_byte {
            break;
        }
        if ch == '\n' && oi < orig_bytes.len() && orig_bytes[oi] != b'\n' {
            continue;
        }
        let step = ch.len_utf8();
        if oi + step <= orig.len() {
            oi += step;
        }
    }
    oi.min(orig.len())
}

fn shape(fonts:&mut FontSystem, p:&ParagraphBlock, size:f32) -> (Buffer,f32,f32,f32,String,Vec<usize>) {
    let ratio = (size/p.style.orig_font_size-0.62)/0.13;
    let pitch = p.style.source_line_pitch;
    let follow_pitch = pitch > 0. && (p.source_lines.len() > 1 || p.source_bbox.h > pitch * 1.45);
    let mut height = if follow_pitch {
        pitch.clamp(size * 1.32, size * 1.85)
    } else {
        size * (1.22 + 0.12 * ratio.clamp(0., 1.))
    };
    let mut buf = Buffer::new(fonts,Metrics::new(size,height));
    buf.set_size(fonts,Some(p.render_bbox.w),None);
    let has_cjk = p.translated_text.chars().any(is_no_space_script);
    // Prefer whole-word wrapping for space-separated scripts (kills `Platfor / m`, `Performa / nce`).
    let wrap_mode = if has_cjk { Wrap::WordOrGlyph } else { Wrap::Word };
    buf.set_wrap(fonts, wrap_mode);

    let apply_text = |b: &mut Buffer, fonts: &mut FontSystem, text: &str, p: &ParagraphBlock| {
        if p.style.is_heading {
            let attrs = base_attrs(fonts, p, size, Weight::SEMIBOLD);
            b.set_text(fonts, text, &attrs, Shaping::Advanced, None);
        } else if let Some(end) = if p.style.bold_prefix {
            translated_bold_prefix_end(&p.translated_text)
        } else {
            translated_explicit_bracket_end(&p.translated_text)
        } {
            let bold_attrs = base_attrs(fonts, p, size, Weight::BOLD);
            let reg_attrs = base_attrs(fonts, p, size, Weight::NORMAL);
            // If we inserted soft newlines inside `text`, apply bolding up to original char count.
            let mapped_end = if text == p.translated_text {
                end
            } else {
                let target_chars = p.translated_text[..end].chars().count();
                let mut seen = 0usize;
                let mut out_b = 0usize;
                for (bi, ch) in text.char_indices() {
                    if ch != '\n' { seen += 1; }
                    if seen >= target_chars {
                        out_b = bi + ch.len_utf8();
                        break;
                    }
                }
                out_b.min(text.len())
            };
            let spans = [
                (&text[..mapped_end], bold_attrs.clone()),
                (&text[mapped_end..], reg_attrs.clone()),
            ];
            b.set_rich_text(fonts, spans, &reg_attrs, Shaping::Advanced, None);
        } else {
            let attrs = base_attrs(fonts, p, size, Weight::NORMAL);
            b.set_text(fonts, text, &attrs, Shaping::Advanced, None);
        }
    };

    let (display_text, byte_map) = if p.style.is_heading {
        let h_attrs = base_attrs(fonts, p, size, Weight::SEMIBOLD);
        if let Some((balanced, map)) =
            balance_heading_two_lines(fonts, &p.translated_text, p.render_bbox.w, &h_attrs, size, height)
        {
            (balanced, map)
        } else if has_cjk {
            let s = polish_cjk_body_breaks(fonts, &p.translated_text, p.render_bbox.w, &h_attrs, size, height)
                .unwrap_or_else(|| p.translated_text.clone());
            (s, Vec::new())
        } else {
            (p.translated_text.clone(), Vec::new())
        }
    } else if has_cjk {
        let b_attrs = base_attrs(fonts, p, size, Weight::NORMAL);
        let s = polish_cjk_body_breaks(fonts, &p.translated_text, p.render_bbox.w, &b_attrs, size, height)
            .unwrap_or_else(|| p.translated_text.clone());
        (s, Vec::new())
    } else {
        (p.translated_text.clone(), Vec::new())
    };

    apply_text(&mut buf, fonts, &display_text, p);
    buf.shape_until_scroll(fonts,false);

    // Measure the true word-wrap max line width BEFORE any glyph-break fallback,
    // so `fit()` prefers shrinking font size over breaking words like `Platfor / m`.
    let word_max_w = buf.layout_runs().map(|r| r.line_w).fold(0., f32::max);
    let mut final_max_w = word_max_w;
    if !has_cjk && word_max_w > p.render_bbox.w + 1.0 && size <= 11.5_f32.max(p.style.orig_font_size * 0.64) {
        buf.set_wrap(fonts, Wrap::WordOrGlyph);
        buf.shape_until_scroll(fonts, false);
        final_max_w = buf.layout_runs().map(|r| r.line_w).fold(0., f32::max);
    }

    if follow_pitch {
        // At a fixed width and font size, line spacing does not affect wrapping.
        // Tighten before shrinking when overflowing, and gently relax when fewer
        // translated lines leave vertical room inside the source paragraph box.
        let rows = buf.layout_runs().count().max(1);
        let available = p.source_bbox.h / rows as f32;
        let next_height = if available < height {
            available.max(size * 1.10)
        } else if rows >= 2 && available > height * 1.05 {
            let relax_cap = (pitch * 1.35).max(size * 1.50);
            available.min(relax_cap)
        } else {
            height
        };
        if (next_height - height).abs() > 0.05 {
            height = next_height;
            buf.set_metrics(fonts, Metrics::new(size, height));
            buf.shape_until_scroll(fonts, false);
            final_max_w = buf.layout_runs().map(|r| r.line_w).fold(0., f32::max);
        }
    }
    let needed = buf.layout_runs().map(|run| run.line_top+run.line_height).fold(0.,f32::max);
    // Use `final_max_w` after any WordOrGlyph fallback so `fit()` does not discard usable sizes.
    let max_line_w = final_max_w;
    // Fractional run heights can accumulate a few ulps at the lower edge.
    let needed = if (needed - p.source_bbox.h).abs() < 0.001 { p.source_bbox.h } else { needed };
    (buf,height,needed,max_line_w,display_text,byte_map)
}

fn fit(fonts:&mut FontSystem,p:&mut ParagraphBlock,extra:f32) -> (Buffer, String, Vec<usize>) {
    let is_multiline = p.source_lines.len() > 1
        || (p.style.source_line_pitch > 0. && p.source_bbox.h > p.style.source_line_pitch * 1.45);
    let mut high = if !is_multiline {
        let h_div = if p.style.is_heading { 1.04 } else { 1.15 };
        (p.source_bbox.h / h_div)
            .min(p.style.orig_font_size * 1.45)
            .max(p.style.orig_font_size)
    } else {
        let pitch = p.style.source_line_pitch;
        let pitch_cap = if pitch > 0. { pitch * 0.88 } else { p.source_bbox.h / 1.15 };
        (p.style.orig_font_size * 1.38).min(pitch_cap)
    }
    .min(p.render_bbox.w.max(p.style.orig_font_size));
    // Never force small captions (e.g. 9px) upward to 11px.
    let floor_base = 11_f32.min(p.style.orig_font_size).max(p.style.orig_font_size * 0.62);
    let mut low = high.min(floor_base);
    let h = p.source_bbox.h;
    let fits_box = |needed_h:f32, max_line_w:f32, limit_h: f32| needed_h <= limit_h && max_line_w <= p.render_bbox.w + 1.;
    let mut best = shape(fonts,p,high);
    if fits_box(best.2,best.3, h) {
        low=high;
    } else if extra > 0. && fits_box(best.2, best.3, h + extra) {
        low = high;
    } else {
        best=shape(fonts,p,low);
        let target_h = if fits_box(best.2, best.3, h + extra) { h + extra } else { h };
        if fits_box(best.2, best.3, target_h) {
            for _ in 0..10 {
                if high-low<=0.5 { break; }
                let mid = (low+high)*0.5;
                let candidate = shape(fonts,p,mid);
                if fits_box(candidate.2, candidate.3, target_h) {
                    low=mid;
                    best=candidate;
                } else { high=mid; }
            }
        }
    }
    p.render_bbox.h=h.max(best.2.min(h+extra));
    p.style.fitted_font_size=low;
    p.style.line_height=best.1;
    p.style.is_truncated=best.2>p.render_bbox.h;
    (best.0, best.4, best.5)
}

/// Anti-aliased SDF rounded translucent scrim drawn once behind the whole paragraph
/// (readability-first fallback on busy/photo backgrounds, zero per-line opaque stripes).
fn draw_paragraph_scrim(img: &mut RgbaImage, r: RectF, color: [u8; 4]) {
    let [sr, sg, sb, sa] = color;
    if sa == 0 {
        return;
    }
    let (iw, ih) = (img.width() as i32, img.height() as i32);
    let pad = 3.0_f32;
    let x0 = (r.x - pad).max(0.0);
    let y0 = (r.y - pad).max(0.0);
    let x1 = (r.right() + pad).min(iw as f32);
    let y1 = (r.bottom() + pad).min(ih as f32);
    let w = x1 - x0;
    let h = y1 - y0;
    if w <= 2.0 || h <= 2.0 {
        return;
    }
    let radius = (w.min(h) * 0.14).clamp(4.0, 10.0);
    let cx = (x0 + x1) * 0.5;
    let cy = (y0 + y1) * 0.5;
    let hw = w * 0.5 - radius;
    let hh = h * 0.5 - radius;
    for py in y0.floor() as i32..y1.ceil() as i32 {
        for px in x0.floor() as i32..x1.ceil() as i32 {
            if px < 0 || py < 0 || px >= iw || py >= ih {
                continue;
            }
            let dx = (px as f32 + 0.5 - cx).abs() - hw;
            let dy = (py as f32 + 0.5 - cy).abs() - hh;
            let dist = (dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0)) - radius;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.0 {
                let a = (sa as f32 * cov).round() as u8;
                img[(px as u32, py as u32)].blend(&Rgba([sr, sg, sb, a]));
            }
        }
    }
}

fn draw(img:&mut RgbaImage,p:&mut ParagraphBlock,buf:&Buffer,display_text:&str,byte_map:&[usize],
    fonts:&mut FontSystem,cache:&mut SwashCache) {
    let r = p.render_bbox;
    if let Some(scrim) = p.style.scrim_color {
        draw_paragraph_scrim(img, r, scrim);
    }
    let align = effective_align(p);
    let content_h = buf.layout_runs().map(|run| run.line_top+run.line_height).fold(0.,f32::max);
    let y_offset = if p.style.keep_top {
        0.
    } else if p.source_lines.len() >= 2 {
        if buf.layout_runs().count() < p.source_lines.len() {
            let factor = if p.style.is_heading { 0.50 } else { 0.30 };
            ((r.h - content_h).max(0.) * factor).min(p.style.source_line_pitch * 0.5)
        } else {
            0.
        }
    } else {
        (r.h - content_h).max(0.) * 0.5
    };
    let [red,green,blue,_] = p.style.fg_color;
    let color = Color::rgb(red,green,blue);
    // LayoutGlyph offsets are line-relative into `display_text`, including across soft wraps.
    let mut starts = vec![0];
    let text = display_text;
    for (i,c) in text.char_indices() {
        if c=='\n' || (c=='\r' && !text[i+1..].starts_with('\n')) { starts.push(i+1); }
    }
    // When `keep_top` aligns a bulleted/list paragraph to line 0, cosmic-text's
    // top half-leading ((line_height - font_size) / 2) pushes line 0 ink below the
    // preserved left bullet dot. Trim that top half-leading so line 0 centers with "•".
    let top_trim = if p.style.keep_top {
        let first_h = p.source_lines.first().map_or(p.style.fitted_font_size, |l| l.bbox.h);
        ((p.style.line_height - p.style.fitted_font_size) * 0.5)
            .min(((p.style.line_height - first_h) * 0.5).max(0.))
            .max(0.)
    } else {
        0.
    };
    let clip_top = (r.y - top_trim).max(0.);
    let already_high_contrast = contrast_ratio(p.style.fg_color, p.style.bg_color) >= 6.0;
    let stroke_shade = if p.style.needs_stroke && p.style.scrim_color.is_none() && !already_high_contrast {
        Some(if contrast_ratio(p.style.fg_color, [255; 4]) > 4.5 { 255u8 } else { 0u8 })
    } else {
        None
    };
    let (img_w, img_h) = (img.width() as i32, img.height() as i32);
    // Use floor() on left/top and ceil() on right/bottom so glyphs never lose 1px on fractional coords (fixes D1).
    let (rx0, rx1) = (r.x.floor() as i32, r.right().ceil() as i32);
    let (ry0, ry1) = (clip_top.floor() as i32, r.bottom().ceil() as i32);
    let halo_offsets: [(i32, i32, u8); 8] = [
        (-1, 0, 3), (1, 0, 3), (0, -1, 3), (0, 1, 3),
        (-1, -1, 5), (1, -1, 5), (-1, 1, 5), (1, 1, 5),
    ];
    for (index,run) in buf.layout_runs().enumerate() {
        let y = r.y+y_offset+run.line_top;
        if y>=r.bottom() { break; }
        let left = run.glyphs.iter().map(|g| g.x).reduce(f32::min).unwrap_or(0.);
        let x = r.x-left+match align {
            TextAlign::Left => 0.,
            TextAlign::Center => (r.w-run.line_w)*0.5,
            TextAlign::Right => r.w-run.line_w,
        };
        if run.line_w>r.w { p.style.is_truncated=true; }
        let Some(&base) = starts.get(run.line_i) else { continue };
        let baseline = (r.y + y_offset + run.line_y - top_trim).round();
        // Pass 1: Draw soft halo behind ALL glyphs first so neighboring halos never
        // overwrite already-rasterized foreground ink pixels.
        if let Some(shade) = stroke_shade {
            for g in run.glyphs {
                let physical = g.physical((x,baseline),1.);
                cache.with_pixels(fonts,physical.cache_key,color,|dx,dy,c| {
                    let base_a = c.a();
                    if base_a == 0 { return; }
                    let px = physical.x+dx;
                    let py = physical.y+dy;
                    for &(ox, oy, div) in &halo_offsets {
                        let a = px + ox;
                        let b = py + oy;
                        if a >= rx0 && a < rx1 && b >= ry0 && b < ry1
                            && a >= 0 && a < img_w && b >= 0 && b < img_h
                        {
                            img[(a as u32,b as u32)].blend(&Rgba([shade, shade, shade, base_a / div]));
                        }
                    }
                });
            }
        }
        // Pass 2: Draw crisp foreground glyph pixels cleanly ON TOP of the halo.
        for g in run.glyphs {
            let physical = g.physical((x,baseline),1.);
            let mask = cache.get_image(fonts, physical.cache_key).as_ref()
                .is_some_and(|image| matches!(image.content, SwashContent::Mask));
            cache.with_pixels(fonts,physical.cache_key,color,|dx,dy,c| {
                let a = physical.x+dx;
                let b = physical.y+dy;
                if a >= rx0 && a < rx1 && b >= ry0 && b < ry1
                    && a >= 0 && a < img_w && b >= 0 && b < img_h
                {
                    let mut rgba = c.as_rgba();
                    if mask { rgba[3] = MASK_ALPHA[rgba[3] as usize]; }
                    img[(a as u32,b as u32)].blend(&Rgba(rgba));
                }
            });
            let Some(cluster) = text.get(base+g.start..base+g.end) else { continue };
            let count = cluster.graphemes(true).count();
            if count==0 || g.w<=0. { continue; }
            let width = g.w/count as f32;
            for (k,(offset,part)) in cluster.grapheme_indices(true).enumerate() {
                let slot = if g.level.is_rtl() { count-1-k } else { k };
                let origin = x+g.x+slot as f32*width;
                let disp_start = base+g.start+offset;
                let disp_end = disp_start+part.len();
                let orig_start = map_display_to_orig_byte(display_text, &p.translated_text, byte_map, disp_start);
                let orig_end = map_display_to_orig_byte(display_text, &p.translated_text, byte_map, disp_end);
                if orig_end <= orig_start { continue; }
                let rect = RectF {
                    x:origin.max(r.x), y,
                    w:(origin+width).min(r.right())-origin.max(r.x),
                    h:run.line_height.min(r.bottom()-y),
                };
                if rect.w>0. {
                    p.glyph_hitboxes.push(CharHitBox {
                        byte_range:orig_start..orig_end,rect,line_index:index,
                    });
                }
            }
        }
    }
    p.glyph_hitboxes.sort_by_key(|h| h.byte_range.start);
    p.glyph_hitboxes.dedup_by(|a,b| {
        if a.byte_range!=b.byte_range { return false; }
        let right = a.rect.right().max(b.rect.right());
        b.rect.x = a.rect.x.min(b.rect.x);
        b.rect.w = right-b.rect.x;
        true
    });
}

/// Propagates right/center alignment from neighboring multiline blocks or peer
/// single-line headings sharing a tight right edge or vertical centerline (e.g. when
/// DocLayout splits a 2-line right-aligned display heading into separate single-line regions).
fn propagate_peer_alignment(paragraphs: &mut [ParagraphBlock]) {
    let n = paragraphs.len();
    if n < 2 {
        return;
    }
    let snapshot: Vec<(RectF, TextAlign, usize, f32, bool)> = paragraphs
        .iter()
        .map(|p| {
            (
                p.source_bbox,
                p.style.align,
                p.source_lines.len(),
                p.style.orig_font_size.max(p.source_bbox.h * 0.65).max(8.0),
                p.style.align_explicit_center,
            )
        })
        .collect();
    for i in 0..n {
        let (ri, ai, li, hi, exp_ci) = snapshot[i];
        if li != 1 || ai != TextAlign::Left || exp_ci {
            continue;
        }
        let mut right_aligned_peer = false;
        let mut center_aligned_peer = false;
        let ci = (ri.x + ri.right()) * 0.5;
        for (j, &(rj, aj, lj, hj, _)) in snapshot.iter().enumerate() {
            if i == j {
                continue;
            }
            let ov_x = ri.right().min(rj.right()) - ri.x.max(rj.x);
            if ov_x <= 0.0 {
                continue;
            }
            let v_gap = if rj.y >= ri.bottom() {
                rj.y - ri.bottom()
            } else if ri.y >= rj.bottom() {
                ri.y - rj.bottom()
            } else {
                0.0
            };
            let h_ref = hi.max(hj);
            if v_gap > h_ref * 3.0 {
                continue;
            }
            let r_diff = (ri.right() - rj.right()).abs();
            let l_diff = (ri.x - rj.x).abs();
            let cj = (rj.x + rj.right()) * 0.5;
            let c_diff = (ci - cj).abs();
            if r_diff <= h_ref * 0.45 && (aj == TextAlign::Right || (lj == 1 && l_diff > h_ref * 0.6)) {
                right_aligned_peer = true;
            } else if c_diff <= h_ref * 0.40 && l_diff > h_ref * 0.5 && r_diff > h_ref * 0.5 && (aj == TextAlign::Center || lj == 1) {
                center_aligned_peer = true;
            }
        }
        if right_aligned_peer {
            paragraphs[i].style.align = TextAlign::Right;
        } else if center_aligned_peer {
            paragraphs[i].style.align = TextAlign::Center;
        }
    }
}

pub fn layout_and_rasterize(base:&RgbaImage, paragraphs:&mut [ParagraphBlock],
    fonts:&mut FontSystem,cache:&mut SwashCache) -> RgbaImage {
    propagate_peer_alignment(paragraphs);
    let mut out=base.clone();
    let boxes: Vec<_> = paragraphs.iter().map(|p| p.source_bbox).collect();
    let mut buffers: Vec<Option<(Buffer, String, Vec<usize>)>> = Vec::with_capacity(paragraphs.len());
    let mut extras: Vec<f32> = Vec::with_capacity(paragraphs.len());
    for p in paragraphs.iter_mut() {
        let r=p.source_bbox;
        p.render_bbox=r;
        if let Some(x) = preserved_gutter(p) {
            p.render_bbox.x = x;
            p.render_bbox.w = r.right() - x;
        }
        p.glyph_hitboxes.clear();
        if p.translated_text.is_empty() || p.style.orig_font_size<=0. {
            buffers.push(None);
            extras.push(0.);
            continue;
        }
        let next = boxes.iter().filter(|b| b.y>r.y && overlap(r,**b)>0.)
            .map(|b| b.y).fold(base.height() as f32,f32::min);
        let extra = (next-r.bottom()-4.).clamp(0.,0.45*r.h);
        let buf = fit(fonts,p,extra);
        buffers.push(Some(buf));
        extras.push(extra);
    }

    // Normalize fitted_font_size across peer paragraphs with the same heading role
    // and similar orig_font_size (<= 20%, fixes B6 heading/body mixing).
    let mut peer_indices: Vec<usize> = paragraphs
        .iter()
        .enumerate()
        .filter(|(i, _)| buffers[*i].is_some())
        .map(|(i, _)| i)
        .collect();
    peer_indices.sort_by(|&a, &b| {
        paragraphs[a]
            .style
            .is_heading
            .cmp(&paragraphs[b].style.is_heading)
            .then_with(|| {
                paragraphs[a]
                    .style
                    .orig_font_size
                    .total_cmp(&paragraphs[b].style.orig_font_size)
            })
    });

    let mut groups: Vec<Vec<usize>> = Vec::new();
    for idx in peer_indices {
        let sz = paragraphs[idx].style.orig_font_size;
        let is_h = paragraphs[idx].style.is_heading;
        if let Some(group) = groups.last_mut() {
            let base_p = &paragraphs[group[0]];
            let base_sz = base_p.style.orig_font_size;
            if base_p.style.is_heading == is_h && base_sz > 0. && (sz - base_sz) / base_sz <= 0.20 {
                group.push(idx);
                continue;
            }
        }
        groups.push(vec![idx]);
    }

    for group in groups {
        if group.len() <= 1 {
            continue;
        }
        let preferred = median_value(group
            .iter()
            .map(|&i| paragraphs[i].style.fitted_font_size)
            .collect());
        for i in group {
            let individual = paragraphs[i].style.fitted_font_size;
            if individual > preferred {
                let target = preferred.max(individual * 0.92);
                if individual > target {
                    let (buf, line_height, needed, _, disp, map) = shape(fonts, &paragraphs[i], target);
                    let h = paragraphs[i].source_bbox.h;
                    paragraphs[i].render_bbox.h = h.max(needed.min(h + extras[i]));
                    paragraphs[i].style.fitted_font_size = target;
                    paragraphs[i].style.line_height = line_height;
                    paragraphs[i].style.is_truncated = needed > paragraphs[i].render_bbox.h;
                    buffers[i] = Some((buf, disp, map));
                }
            } else if individual < preferred {
                // DBNet box-height jitter can slightly under-estimate `orig_font_size` on one
                // peer paragraph; promote it to the peer median `preferred` whenever it fits cleanly.
                let (buf, line_height, needed, max_w, disp, map) = shape(fonts, &paragraphs[i], preferred);
                let h = paragraphs[i].source_bbox.h;
                if max_w <= paragraphs[i].render_bbox.w + 0.5 && needed <= h + extras[i] {
                    paragraphs[i].render_bbox.h = h.max(needed.min(h + extras[i]));
                    paragraphs[i].style.fitted_font_size = preferred;
                    paragraphs[i].style.line_height = line_height;
                    paragraphs[i].style.is_truncated = false;
                    buffers[i] = Some((buf, disp, map));
                }
            }
        }
    }

    for (p, buf) in paragraphs.iter_mut().zip(buffers) {
        if let Some((buf, disp, map)) = buf {
            draw(&mut out, p, &buf, &disp, &map, fonts, cache);
        }
    }
    out
}
