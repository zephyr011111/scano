pub fn smart_target_lang(text: &str, override_target: Option<&str>) -> String {
    if let Some(target) = override_target.filter(|s| !s.trim().is_empty() && *s != "auto") {
        return target.into();
    }

    let mut total = 0;
    let mut han = 0;
    let mut kana_or_hangul = false;
    for c in text.chars() {
        total += 1usize;
        match c as u32 {
            0x4E00..=0x9FFF => han += 1usize,
            0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F |
            0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => kana_or_hangul = true,
            _ => {}
        }
    }
    if han > 0 && (han * 5 >= total || !kana_or_hangul) {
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
        for text in ["", "Hello", "こんにちは", "これは本です", "한국어입니다文"] {
            assert_eq!(smart_target_lang(text, None), "zh-CHS");
        }
        for text in ["你好", "Hello world 中", "あいうえ中"] {
            assert_eq!(smart_target_lang(text, Some("auto")), "en");
        }
        assert_eq!(smart_target_lang("中文", Some("")), "en");
        assert_eq!(smart_target_lang("Hello", Some("ja")), "ja");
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
