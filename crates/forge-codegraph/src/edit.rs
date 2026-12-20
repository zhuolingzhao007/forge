//! Semantic editing helper (Phase B07): replace a symbol's brace-delimited body
//! after resolving the symbol and verifying the exact byte range.
//!
//! Parsing is syntax-level (reuses the local CodeGraph symbol scanner); the
//! replacement body must have balanced braces and cannot contain top-level
//! closing braces. File version/hash checks and write policy remain enforced by
//! `ToolGateway`.

use super::*;
use std::path::Path;

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0usize];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn rust_char_literal_end(bytes: &[u8], quote_idx: usize) -> Option<usize> {
    let rest = &bytes[quote_idx + 1..];
    if rest.is_empty() {
        return None;
    }
    if rest[0] == b'\\' {
        // escape sequence like '\n', '\u{1F600}'
        let mut i = 1usize;
        let limit = rest.len().min(12);
        while i < limit {
            if rest[i] == b'\'' && i >= 2 {
                return Some(quote_idx + 1 + i + 1);
            }
            if rest[i] == b'\\' {
                return None;
            }
            i += 1;
        }
        None
    } else {
        let ch_len = std::str::from_utf8(rest).ok()?.chars().next()?.len_utf8();
        if rest.len() > ch_len && rest[ch_len] == b'\'' {
            Some(quote_idx + 1 + ch_len + 1)
        } else {
            None
        }
    }
}

/// Find the first `{ ... }` body starting at `start` and ending before `limit`.
fn scan_body(text: &str, start: usize, limit: usize, lang: &str) -> Option<(usize, usize)> {
    let bytes = text.as_bytes();
    let limit = limit.min(bytes.len());
    let mut i = start;
    let mut depth = 0i32;
    let mut open: Option<usize> = None;
    let mut quote: Option<u8> = None;
    while i < limit {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && q != b'`' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < limit && bytes[i + 1] == b'/' {
            i += 2;
            while i < limit && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < limit && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < limit && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(limit);
            continue;
        }
        if b == b'"' || b == b'`' {
            quote = Some(b);
            i += 1;
            continue;
        }
        if b == b'\'' {
            if lang == "rust" {
                if let Some(end) = rust_char_literal_end(bytes, i) {
                    i = end.min(limit);
                    continue;
                }
                i += 1;
                continue;
            } else if matches!(lang, "typescript" | "javascript" | "swift" | "kotlin" | "java" | "c") {
                quote = Some(b'\'');
                i += 1;
                continue;
            }
        }
        if b == b'{' {
            if open.is_none() {
                open = Some(i);
                depth = 1;
            } else {
                depth += 1;
            }
        } else if b == b'}' && open.is_some() {
            depth -= 1;
            if depth == 0 {
                return Some((open.unwrap(), i));
            }
        }
        i += 1;
    }
    None
}

fn body_braces_balanced(body: &str, lang: &str) -> bool {
    let bytes = body.as_bytes();
    let mut i = 0usize;
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == b'\\' && q != b'`' {
                i += 2;
                continue;
            }
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        match b {
            b'"' | b'`' => quote = Some(b),
            b'\'' if lang != "rust" => quote = Some(b),
            b'\'' if lang == "rust" => {
                if let Some(end) = rust_char_literal_end(bytes, i) {
                    i = end;
                    continue;
                }
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    depth == 0
}

/// Locate a symbol definition and its brace body byte range.
pub fn symbol_body_range(
    path: &str,
    text: &str,
    symbol_query: &str,
) -> Result<(SymbolInfo, usize, usize), ForgeError> {
    let query = symbol_query.trim();
    if query.is_empty() {
        return Err(ForgeError::InvalidInput("symbol name cannot be empty".into()));
    }
    let Some(lang) = language_for(Path::new(path)) else {
        return Err(ForgeError::InvalidInput(format!(
            "semantic edit is not supported for this file type: {path}"
        )));
    };
    let lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    let file = SourceFile { path: path.replace('\\', "/"), lang, lines };
    let symbols = extract_symbols(&file);
    let matches: Vec<&SymbolInfo> = symbols
        .iter()
        .filter(|s| s.stable_key == query || s.name == query)
        .collect();
    let symbol = match matches.as_slice() {
        [] => {
            return Err(ForgeError::InvalidInput(format!(
                "symbol not found in {path}: {query}"
            )))
        }
        [one] => (*one).clone(),
        many => {
            if let Some(exact) = many.iter().find(|s| s.stable_key == query) {
                (*exact).clone()
            } else {
                return Err(ForgeError::InvalidInput(format!(
                    "symbol '{query}' is ambiguous in {path}; pass its stable_key (e.g. {})",
                    many[0].stable_key
                )));
            }
        }
    };
    let body_kinds = [
        "function", "method", "class", "struct", "enum", "trait", "impl", "interface", "module",
        "object", "extension", "protocol", "namespace", "macro",
    ];
    if !body_kinds.contains(&symbol.kind.as_str()) {
        return Err(ForgeError::InvalidInput(format!(
            "symbol '{}' ({}) has no brace-delimited body",
            symbol.name, symbol.kind
        )));
    }
    let offsets = line_starts(text);
    let start = *offsets
        .get(symbol.line.saturating_sub(1) as usize)
        .ok_or_else(|| ForgeError::InvalidInput("symbol line outside file".into()))?;
    // Scan to the matching closing brace; declarations without a body were
    // excluded by the kind filter above, and a `;` before the first `{` means
    // there is no body (e.g. a forward declaration).
    let (open, close) = scan_body(text, start, text.len(), lang).ok_or_else(|| {
        ForgeError::InvalidInput(format!(
            "symbol '{}' has no brace-delimited body in {path}",
            symbol.name
        ))
    })?;
    let prefix_end = open.min(start + 4000);
    let prefix = &text[start..prefix_end];
    if let Some(semi) = prefix.find(';') {
        if start + semi < open {
            return Err(ForgeError::InvalidInput(format!(
                "symbol '{}' has no brace-delimited body in {path}",
                symbol.name
            )));
        }
    }
    Ok((symbol, open, close))
}

/// Replace the body of `symbol` (text between its outer braces) with `new_body`.
/// Returns the updated source and resolved symbol metadata.
pub fn replace_symbol_body_text(
    path: &str,
    text: &str,
    symbol_query: &str,
    new_body: &str,
) -> Result<(String, SymbolInfo), ForgeError> {
    let lang = language_for(Path::new(path)).unwrap_or("");
    let (symbol, open, close) = symbol_body_range(path, text, symbol_query)?;
    if !body_braces_balanced(new_body, lang) {
        return Err(ForgeError::InvalidInput(
            "new body has unbalanced braces (or a top-level closing brace)".into(),
        ));
    }
    let mut updated = String::with_capacity(text.len() + new_body.len());
    updated.push_str(&text[..=open]);
    updated.push_str(new_body);
    updated.push_str(&text[close..]);
    Ok((updated, symbol))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_ts_function_body_preserving_signature_and_other_functions() {
        let source = "export function OrdersSheet(props: Props) {\n  return 1;\n}\n\nexport function Other() {\n  return 2;\n}\n";
        let (updated, symbol) = replace_symbol_body_text(
            "src/orders.ts",
            source,
            "OrdersSheet",
            "\n  const props = undefined;\n  return props ? 3 : 4;\n",
        )
        .unwrap();
        assert_eq!(symbol.name, "OrdersSheet");
        assert!(updated.starts_with("export function OrdersSheet(props: Props) {"));
        assert!(updated.contains("return props ? 3 : 4;"));
        assert!(updated.contains("export function Other() {\n  return 2;\n}"));
        assert!(!updated.contains("return 1;"));
        // stable_key also resolves the symbol
        let (updated2, _) = replace_symbol_body_text(
            "src/orders.ts",
            &updated,
            "src/orders.ts::function::OrdersSheet",
            "\n  return 5;\n",
        )
        .unwrap();
        assert!(updated2.contains("return 5;"));
    }

    #[test]
    fn handles_rust_lifetimes_multiline_signatures_and_rejects_bad_bodies() {
        let source = "pub fn calc<'a>(input: &'a str) -> usize {\n    let brace = \"}\";\n    input.len()\n}\n\npub fn next() -> usize {\n    7\n}\n";
        let (updated, symbol) = replace_symbol_body_text(
            "src/lib.rs",
            source,
            "calc",
            "\n    let brace = \"{\";\n    brace.len()\n",
        )
        .unwrap();
        assert_eq!(symbol.kind, "function");
        assert!(updated.contains("fn calc<'a>(input: &'a str) -> usize {\n    let brace = \"{\";"));
        assert!(updated.contains("pub fn next() -> usize {\n    7\n}"));

        let multiline = "export function Foo(\n  a: number,\n) {\n  // }\n  return a;\n}\n";
        let (updated, _) = replace_symbol_body_text("src/foo.ts", multiline, "Foo", "\n  return a + 1;\n").unwrap();
        assert!(updated.contains("export function Foo(\n  a: number,\n) {\n  return a + 1;\n}"));

        let err = replace_symbol_body_text("src/foo.ts", multiline, "Foo", "\n  if (x) {\n").unwrap_err();
        assert!(err.to_string().contains("unbalanced braces"));
        let err = replace_symbol_body_text("src/foo.ts", multiline, "Foo", "\n  } else {\n").unwrap_err();
        assert!(err.to_string().contains("unbalanced braces"));
        let err = replace_symbol_body_text("src/foo.ts", multiline, "Missing", "\n  x;\n").unwrap_err();
        assert!(err.to_string().contains("symbol not found"));
    }

    #[test]
    fn unsupported_language_and_non_body_symbols_are_rejected() {
        let err = replace_symbol_body_text("notes.txt", "hello", "x", "y").unwrap_err();
        assert!(err.to_string().contains("not supported"));
        let err = replace_symbol_body_text("src/a.ts", "export const X = 1;\n", "X", "2").unwrap_err();
        assert!(err.to_string().contains("no brace-delimited body"));
    }
}
