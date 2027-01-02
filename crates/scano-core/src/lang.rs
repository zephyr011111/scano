fn is_han_char(c: char) -> bool {
    matches!(
        c as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF | 0x20000..=0x2EBEF
    )
}

fn is_kana_char(c: char) -> bool {
    let u = c as u32;
    // Exclude U+30FB ('・'), which is also used as a name middle dot in Chinese.
    matches!(u, 0x3040..=0x309F | 0x30A0..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F)
        && u != 0x30FB
}

fn is_japanese_grammar_kana(c: char) -> bool {
    matches!(
        c,
        'は' | 'が' | 'を' | 'に' | 'で' | 'と' | 'も' | 'へ' | 'て' | 'た' | 'だ' | 'る' | 'し'
            | 'す' | 'ま'
    )
}

fn is_hangul_char(c: char) -> bool {
    matches!(c as u32, 0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF)
}

fn is_cyrillic_char(c: char) -> bool {
    matches!(c as u32, 0x0400..=0x04FF | 0x0500..=0x052F)
}

fn is_arabic_char(c: char) -> bool {
    matches!(
        c as u32,
        0x0600..=0x06FF | 0x0750..=0x077F | 0x08A0..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF
    )
}

fn is_hebrew_char(c: char) -> bool {
    matches!(c as u32, 0x0590..=0x05FF)
}

fn is_thai_char(c: char) -> bool {
    matches!(c as u32, 0x0E00..=0x0E7F)
}

fn is_devanagari_char(c: char) -> bool {
    matches!(c as u32, 0x0900..=0x097F)
}

/// Detects the dominant script-level source language code for fallback routing and TTS.
pub fn detect_source_lang(text: &str) -> &'static str {
    let mut han = 0usize;
    let mut kana = 0usize;
    let mut has_ja_grammar = false;
    let mut has_no_particle = false;
    let mut hangul = 0usize;
    let mut cyrillic = 0usize;
    let mut arabic = 0usize;
    let mut hebrew = 0usize;
    let mut thai = 0usize;
    let mut devanagari = 0usize;
    for c in text.chars() {
        if is_kana_char(c) {
            kana += 1;
            if is_japanese_grammar_kana(c) {
                has_ja_grammar = true;
            } else if c == 'の' {
                has_no_particle = true;
            }
        } else if is_han_char(c) {
            han += 1;
        } else if is_hangul_char(c) {
            hangul += 1;
        } else if is_cyrillic_char(c) {
            cyrillic += 1;
        } else if is_arabic_char(c) {
            arabic += 1;
        } else if is_hebrew_char(c) {
            hebrew += 1;
        } else if is_thai_char(c) {
            thai += 1;
        } else if is_devanagari_char(c) {
            devanagari += 1;
        }
    }
    let cjk_total = han + kana;
    // Detect Japanese before Chinese: any meaningful kana (>=10% of Han+kana,
    // or explicit Japanese grammar kana, or 'の' in a short CJK phrase) means Japanese.
    if kana > 0 && (kana * 10 >= cjk_total || has_ja_grammar || (has_no_particle && cjk_total <= 12))
    {
        return "ja";
    }
    if hangul > 0 && hangul * 10 >= han + hangul {
        return "ko";
    }
    if cyrillic > 0 && cyrillic >= han {
        return "ru";
    }
    if arabic > 0 && arabic >= han {
        return "ar";
    }
    if hebrew > 0 && hebrew >= han {
        return "he";
    }
    if thai > 0 && thai >= han {
        return "th";
    }
    if devanagari > 0 && devanagari >= han {
        return "hi";
    }
    if han > 0 {
        return "zh-CHS";
    }
    "en"
}

pub fn smart_target_lang(text: &str, override_target: Option<&str>) -> String {
    if let Some(target) = override_target.filter(|s| !s.trim().is_empty() && *s != "auto") {
        return target.into();
    }
    if detect_source_lang(text) == "zh-CHS" {
        "en".into()
    } else {
        "zh-CHS".into()
    }
}

/// Strips common leading/trailing punctuation so pasted words like `"apple."`
/// or `"(hello)"` still trigger dictionary lookup cleanly.
pub fn clean_dict_query(text: &str) -> &str {
    text.trim().trim_matches(|c: char| {
        matches!(
            c,
            '.' | ',' | '!' | '?' | ';' | ':' | '"' | '\'' | '(' | ')' | '[' | ']'
                | '。' | '，' | '！' | '？' | '；' | '：' | '“' | '”' | '（' | '）'
        )
    })
}

pub fn is_dict_query(text: &str) -> bool {
    let text = clean_dict_query(text);
    let len = text.chars().count();
    if !(1..=40).contains(&len) || text.contains(['\r', '\n']) {
        return false;
    }
    // 1..=4 pure CJK characters (Chinese word lookup via Youdao /ce).
    if len <= 4 && text.chars().all(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
        return true;
    }
    // 1..=3 English words (allowing internal hyphens and apostrophes like `don't`).
    let mut words = text.split_ascii_whitespace();
    words.by_ref().take(3).all(|word| {
        word.split(['-', '\''])
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphabetic()))
    }) && words.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_and_override() {
        // Non-Chinese scripts always auto-target Simplified Chinese.
        for text in [
            "",
            "Hello",
            "こんにちは",
            "これは本です",
            "今日は晴れです",
            "日本語の翻訳",
            "株式会社三菱UFJ銀行の口座",
            "あいうえ中",
            "カタカナ",
            "한국어입니다文",
            "안녕하세요",
            "Привет мир",
            "مرحبا بالعالم",
            "שלום עולם",
            "สวัสดีครับ",
            "नमस्ते दुनिया",
        ] {
            assert_eq!(smart_target_lang(text, None), "zh-CHS", "text={text:?}");
        }
        // Pure Chinese (including Chinese middle dot '・' and long text with one 'の') targets English.
        for text in [
            "你好",
            "中文・测试",
            "Hello world 中",
            "这是一段很长的纯中文段落说明产品设计原则和排版细节以及茶の文化背景介绍",
        ] {
            assert_eq!(smart_target_lang(text, Some("auto")), "en", "text={text:?}");
        }
        assert_eq!(smart_target_lang("中文", Some("")), "en");
        assert_eq!(smart_target_lang("Hello", Some("ja")), "ja");
        // Check detect_source_lang directly.
        assert_eq!(detect_source_lang("今日は晴れです"), "ja");
        assert_eq!(detect_source_lang("日本語の翻訳"), "ja");
        assert_eq!(detect_source_lang("你好世界"), "zh-CHS");
        assert_eq!(detect_source_lang("한국어입니다文"), "ko");
        assert_eq!(detect_source_lang("Привет мир"), "ru");
        assert_eq!(detect_source_lang("مرحبا بالعالم"), "ar");
        assert_eq!(detect_source_lang("Hello world"), "en");
    }

    #[test]
    fn dictionary_queries() {
        for text in [
            " a ",
            "well-known",
            "don't",
            "hello!",
            "yes。",
            "中文",
            "苹果",
            "look up",
            "state-of-the-art design tool",
            &"a".repeat(40),
        ] {
            assert!(is_dict_query(text), "expected dict query: {text:?}");
        }
        for text in [
            "",
            "一二三四五",
            "one\ntwo",
            "a--b",
            "-word",
            "abc2",
            "this is too long",
            &"a".repeat(41),
        ] {
            assert!(!is_dict_query(text), "expected non-dict query: {text:?}");
        }
    }
}
