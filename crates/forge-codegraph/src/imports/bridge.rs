//! Bridge-route links between TS `api("/...")` / route keys and Rust route handlers.

use std::collections::BTreeSet;
use std::path::Path;

use super::lex::{is_ident_char, quoted_literals};

fn is_route_literal(s: &str) -> bool {
    s.len() >= 2
        && s.starts_with('/')
        && !s.contains("//")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '/')
}

fn extract_ts_routes(text: &str) -> BTreeSet<String> {
    let mut routes = BTreeSet::new();
    for raw_line in text.lines() {
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        let bytes = raw_line.as_bytes();
        let mut idx = 0;
        while idx + 3 <= bytes.len() {
            if &bytes[idx..idx + 3] == b"api" {
                let prev_ok =
                    idx == 0 || (!is_ident_char(bytes[idx - 1] as char) && bytes[idx - 1] != b'$');
                if prev_ok {
                    let mut cursor = idx + 3;
                    while cursor < bytes.len() && (bytes[cursor] as char).is_ascii_whitespace() {
                        cursor += 1;
                    }
                    if cursor < bytes.len() && bytes[cursor] == b'(' {
                        cursor += 1;
                        while cursor < bytes.len() && (bytes[cursor] as char).is_ascii_whitespace()
                        {
                            cursor += 1;
                        }
                        if cursor < bytes.len() && (bytes[cursor] == b'"' || bytes[cursor] == b'\'')
                        {
                            if let Some((_, lit)) =
                                quoted_literals(&raw_line[cursor..]).into_iter().next()
                            {
                                if is_route_literal(&lit) {
                                    routes.insert(lit);
                                }
                            }
                        }
                    }
                }
            }
            idx += 1;
        }
        if trimmed.starts_with('"') || trimmed.starts_with('\'') {
            if let Some((pos, lit)) = quoted_literals(trimmed).into_iter().next() {
                let after_quote = pos + lit.len() + 2;
                if after_quote <= trimmed.len()
                    && trimmed[after_quote..].trim_start().starts_with(':')
                    && is_route_literal(&lit)
                {
                    routes.insert(lit);
                }
            }
        }
    }
    routes
}

fn extract_rust_route_literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.contains("#[cfg(test)]") {
            break;
        }
        for (_, lit) in quoted_literals(line) {
            if is_route_literal(&lit) {
                out.push(lit);
            }
        }
    }
    out
}

fn literal_matches_route(lit: &str, route: &str) -> bool {
    route == lit || (lit.ends_with('/') && route.starts_with(lit))
}

fn best_handler_for_route<'a>(
    route: &str,
    rust_handlers: &'a [(String, Vec<String>)],
) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for (rs_path, literals) in rust_handlers {
        let best_len = literals
            .iter()
            .filter(|lit| literal_matches_route(lit.as_str(), route))
            .map(String::len)
            .max();
        if let Some(len) = best_len {
            let better = match &best {
                None => true,
                Some((cur_len, cur_path)) => {
                    len > *cur_len || (len == *cur_len && rs_path.as_str() < *cur_path)
                }
            };
            if better {
                best = Some((len, rs_path.as_str()));
            }
        }
    }
    best.map(|(_, path)| path)
}

/// Pure bridge-link matcher: returns sorted, deduplicated `(ts_src_path, rust_dst_path)` pairs.
/// Exact literal beats `starts_with` prefix literal; ties break by ascending Rust file path.
/// Test files and `#[cfg(test)]` regions are excluded.
pub fn bridge_links_from_sources(
    ts_sources: &[(String, String)],
    rust_sources: &[(String, String)],
) -> Vec<(String, String)> {
    let rust_handlers: Vec<(String, Vec<String>)> = rust_sources
        .iter()
        .filter(|(path, _)| !crate::is_test_path(path))
        .map(|(path, text)| (path.clone(), extract_rust_route_literals(text)))
        .collect();

    let mut pairs = BTreeSet::new();
    for (ts_path, ts_text) in ts_sources {
        for route in extract_ts_routes(ts_text) {
            if let Some(rs_path) = best_handler_for_route(&route, &rust_handlers) {
                pairs.insert((ts_path.clone(), rs_path.to_string()));
            }
        }
    }
    pairs.into_iter().collect()
}

fn is_ts_source_path(path: &str) -> bool {
    matches!(
        Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs"
    )
}

/// IO wrapper around `bridge_links_from_sources` over workspace files.
pub fn collect_bridge_links(root: &Path, files: &[String]) -> Vec<(String, String)> {
    let mut ts_sources = Vec::new();
    let mut rust_sources = Vec::new();
    for path in files {
        let is_ts = is_ts_source_path(path);
        let is_rs = path.ends_with(".rs") && !is_ts && !crate::is_test_path(path);
        if !is_ts && !is_rs {
            continue;
        }
        let Ok(Some(text)) = crate::source::read_source(root, path) else {
            continue;
        };
        if is_ts {
            ts_sources.push((path.clone(), text));
        } else {
            rust_sources.push((path.clone(), text));
        }
    }
    bridge_links_from_sources(&ts_sources, &rust_sources)
}
