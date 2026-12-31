//! Small line-level lexical helpers shared by import and bridge extractors.

pub(super) fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(super) fn ends_with_keyword(text: &str, keyword: &str) -> bool {
    if !text.ends_with(keyword) {
        return false;
    }
    let prefix = &text[..text.len() - keyword.len()];
    match prefix.chars().next_back() {
        None => true,
        Some(c) => !is_ident_char(c),
    }
}

pub(super) fn ends_with_call(text: &str, callee: &str) -> bool {
    let trimmed = text.trim_end();
    if !trimmed.ends_with('(') {
        return false;
    }
    ends_with_keyword(trimmed[..trimmed.len() - 1].trim_end(), callee)
}

/// Scans `"` and `'` literals on one line. Returns `(byte index of opening quote, inner text)`
/// in source order, stopping at an unclosed quote or a trailing `//` comment.
pub(super) fn quoted_literals(line: &str) -> Vec<(usize, String)> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'"' || b == b'\'' {
            let open_idx = i;
            let quote = b;
            i += 1;
            let content_start = i;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < bytes.len() {
                out.push((open_idx, line[content_start..i].to_string()));
                i += 1;
                continue;
            }
            break;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            break;
        }
        i += 1;
    }
    out
}
