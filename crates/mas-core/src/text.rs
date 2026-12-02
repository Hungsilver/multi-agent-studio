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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        assert!(looks_binary(b"a\0b"));
        assert!(!looks_binary(b"abc"));
        assert_eq!(decode_utf8(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(truncate_chars("tiếng việt", 4), "tiến");
    }
}
