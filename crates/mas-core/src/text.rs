//! Small text helpers shared by modules.

/// True when the bytes look binary (a NUL in the first 8 KB), like git's heuristic.
pub fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|b| *b == 0)
}

/// Lossy UTF-8 decode that also strips a leading BOM.
pub fn decode_utf8(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    String::from_utf8_lossy(b).into_owned()
}

/// Truncate to at most `max` chars on a char boundary.
pub fn truncate_chars(s: &str, max: usize) -> &str {
    match s.char_indices().nth(max) {
        Some((i, _)) => &s[..i],
        None => s,
    }
}

/// Lowercase and drop Vietnamese diacritics, for search. Exactly one char out per char in,
/// so char positions in the folded text match the original.
pub fn fold(s: &str) -> String {
    s.chars()
        .map(|c| {
            let c = c.to_lowercase().next().unwrap_or(c);
            match c {
                'à'..='ã' | 'ă' | 'ạ'..='ặ' => 'a',
                'è'..='ê' | 'ẹ'..='ệ' => 'e',
                'ì' | 'í' | 'ĩ' | 'ỉ' | 'ị' => 'i',
                'ò'..='õ' | 'ơ' | 'ọ'..='ợ' => 'o',
                'ù' | 'ú' | 'ũ' | 'ư' | 'ụ'..='ự' => 'u',
                'ý' | 'ỳ'..='ỹ' => 'y',
                'đ' => 'd',
                _ => c,
            }
        })
        .collect()
}

/// First match of `needle` (already folded) in `text`, as one line of about `width` chars around it.
pub fn snippet(text: &str, needle: &str, width: usize) -> Option<String> {
    let folded = fold(text);
    let at = folded[..folded.find(needle)?].chars().count();
    let start = at.saturating_sub(width / 3);
    let cut: String = text.chars().skip(start).take(width).collect();
    let more = text.chars().nth(start + width).is_some();
    let line = cut.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(format!("{}{line}{}", if start > 0 { "…" } else { "" }, if more { "…" } else { "" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_vietnamese_one_to_one() {
        assert_eq!(fold("ĐƯỜNG Ặ ẹ ệ ỗ ợ ự ỹ ý ĩ ị"), "duong a e e o o u y y i i");
        let s = "Sửa lỗi đăng nhập";
        assert_eq!(fold(s).chars().count(), s.chars().count());
        assert_eq!(snippet(s, "dang nhap", 80).unwrap(), s);
        assert_eq!(snippet(&format!("{} lỗi {}", "x ".repeat(50), "y ".repeat(50)), "loi", 12).unwrap(), "…x lỗi y y…");
        assert!(snippet(s, "khong co", 80).is_none());
    }

    #[test]
    fn helpers() {
        assert!(looks_binary(b"a\0b"));
        assert!(!looks_binary(b"abc"));
        assert_eq!(decode_utf8(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(truncate_chars("tiếng việt", 4), "tiến");
    }
}
