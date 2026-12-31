//! Per-language source import extraction and workspace file loading.

use std::collections::BTreeSet;
use std::path::Path;

use forge_domain::ForgeError;

use super::FileImport;
use super::lex::{ends_with_call, ends_with_keyword, is_ident_char, quoted_literals};

fn strip_rust_vis(trimmed: &str) -> &str {
    let mut rest = trimmed.trim_start();
    loop {
        if let Some(after_pub) = rest.strip_prefix("pub") {
            if after_pub.starts_with(' ') || after_pub.starts_with('\t') {
                rest = after_pub.trim_start();
                continue;
            }
            if after_pub.starts_with('(') {
                if let Some(close) = after_pub.find(')') {
                    rest = after_pub[close + 1..].trim_start();
                    continue;
                }
            }
        }
        return rest;
    }
}

fn split_top_level_commas(inner: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, ch) in inner.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push(inner[start..idx].trim().to_string());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let last = inner[start..].trim();
    if !last.is_empty() {
        parts.push(last.to_string());
    }
    parts.into_iter().filter(|p| !p.is_empty()).collect()
}

fn expand_brace_tree(input: &str, depth: usize) -> Vec<String> {
    if depth > 16 {
        return vec![input.trim().to_string()];
    }
    let Some(open) = input.find('{') else {
        return vec![input.trim().to_string()];
    };
    let bytes = input.as_bytes();
    let mut level = 0usize;
    let mut close = None;
    for idx in open..bytes.len() {
        if bytes[idx] == b'{' {
            level += 1;
        } else if bytes[idx] == b'}' {
            level = level.saturating_sub(1);
            if level == 0 {
                close = Some(idx);
                break;
            }
        }
    }
    let Some(close) = close else {
        return vec![input.trim().to_string()];
    };
    let prefix = &input[..open];
    let inner = &input[open + 1..close];
    let suffix = &input[close + 1..];
    let mut out = Vec::new();
    for part in split_top_level_commas(inner) {
        out.extend(expand_brace_tree(&format!("{prefix}{part}{suffix}"), depth + 1));
    }
    out
}

fn normalize_rust_leaf(raw: &str) -> Option<String> {
    let mut leaf = raw.trim().to_string();
    if let Some((head, _)) = leaf.rsplit_once(" as ") {
        leaf = head.trim().to_string();
    }
    if let Some(glob_base) = leaf.strip_suffix("::*") {
        leaf = glob_base.trim().to_string();
    }
    if leaf == "self" || leaf.is_empty() {
        return None;
    }
    if let Some(parent) = leaf.strip_suffix("::self") {
        leaf = parent.to_string();
    }
    while leaf.ends_with("::") {
        leaf.truncate(leaf.len() - 2);
    }
    Some(leaf)
}

fn parse_rust_use(line_no: u32, tree: &str, out: &mut BTreeSet<(u32, String)>) {
    for leaf in expand_brace_tree(tree.trim(), 0) {
        if let Some(clean) = normalize_rust_leaf(&leaf) {
            out.insert((line_no, format!("rs:{clean}")));
        }
    }
}

fn is_rust_use_line(trimmed: &str) -> bool {
    let rest = strip_rust_vis(trimmed);
    rest.starts_with("use ") || rest.starts_with("use\t")
}

fn extract_rust_imports(text: &str, out: &mut BTreeSet<(u32, String)>) {
    let mut pending: Option<(u32, String)> = None;
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        if let Some((_, buf)) = pending.as_mut() {
            let clean = raw_line.split("//").next().unwrap_or("");
            buf.push(' ');
            buf.push_str(clean.trim());
            if clean.contains(';') {
                if let Some((start_line, stmt)) = pending.take() {
                    if let Some(semi) = stmt.find(';') {
                        parse_rust_use(start_line, &stmt[..semi], out);
                    }
                }
            }
            continue;
        }
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        if is_rust_use_line(trimmed) {
            let rest = strip_rust_vis(trimmed);
            let clean = rest[3..]
                .split("//")
                .next()
                .unwrap_or("")
                .trim()
                .to_string();
            if let Some(semi) = clean.find(';') {
                parse_rust_use(line_no, &clean[..semi], out);
            } else {
                pending = Some((line_no, clean));
            }
            continue;
        }
        let vis_rest = strip_rust_vis(trimmed);
        if let Some(after_mod) = vis_rest.strip_prefix("mod ") {
            let after_trim = after_mod.trim_start();
            let name_part = after_trim.split(';').next().unwrap_or("").trim();
            if name_part.len() <= after_trim.len()
                && after_trim[name_part.len()..].trim_start().starts_with(';')
                && !name_part.is_empty()
                && name_part.chars().all(is_ident_char)
            {
                out.insert((line_no, format!("rs:mod:{name_part}")));
            }
        }
    }
}

fn extract_ts_imports(text: &str, out: &mut BTreeSet<(u32, String)>) {
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("//") || trimmed.starts_with("/*") || trimmed.starts_with('*') {
            continue;
        }
        for (pos, lit) in quoted_literals(raw_line) {
            if lit.is_empty() || lit.contains("${") {
                continue;
            }
            let before = raw_line[..pos].trim_end();
            let is_from = ends_with_keyword(before, "from");
            let is_side_effect_import = ends_with_keyword(before, "import");
            let is_call = ends_with_call(before, "require") || ends_with_call(before, "import");
            if is_from || is_side_effect_import || is_call {
                out.insert((line_no, format!("ts:{lit}")));
            }
        }
    }
}

fn py_module_name(token: &str) -> &str {
    token.split_whitespace().next().unwrap_or("")
}

fn extract_py_imports(text: &str, out: &mut BTreeSet<(u32, String)>) {
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with('#') {
            continue;
        }
        let clean = raw_line.split('#').next().unwrap_or("").trim();
        if let Some(rest) = clean.strip_prefix("import ") {
            for part in rest.split(',') {
                let name = py_module_name(part);
                let valid_start = name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
                if valid_start {
                    out.insert((line_no, format!("py:{name}")));
                }
            }
        } else if let Some(rest) = clean.strip_prefix("from ") {
            if let Some(pos) = rest.find(" import ") {
                let mod_part = rest[..pos].trim();
                if mod_part.is_empty() {
                    continue;
                }
                out.insert((line_no, format!("py:{mod_part}")));
                let names_part = rest[pos + 8..].trim();
                let unwrapped = names_part.trim_matches(|c| c == '(' || c == ')');
                for item in unwrapped.split(',') {
                    let name = py_module_name(item.trim());
                    if name.is_empty() || name == "*" {
                        continue;
                    }
                    let joined = if mod_part.ends_with('.') {
                        format!("{mod_part}{name}")
                    } else {
                        format!("{mod_part}.{name}")
                    };
                    out.insert((line_no, format!("py:{joined}")));
                }
            }
        }
    }
}

fn go_spec_insert(lit: &str, line_no: u32, out: &mut BTreeSet<(u32, String)>) {
    if !lit.is_empty() && !lit.chars().any(char::is_whitespace) {
        out.insert((line_no, format!("go:{lit}")));
    }
}

fn extract_go_imports(text: &str, out: &mut BTreeSet<(u32, String)>) {
    let mut in_block = false;
    for (idx, raw_line) in text.lines().enumerate() {
        let line_no = (idx + 1) as u32;
        let trimmed = raw_line.trim_start();
        if trimmed.starts_with("//") {
            continue;
        }
        let clean = raw_line.split("//").next().unwrap_or("");
        let t = clean.trim();
        if !in_block {
            if let Some(rest) = t.strip_prefix("import") {
                if !rest.starts_with(char::is_whitespace) && !rest.starts_with('(') {
                    continue;
                }
                let rest_trimmed = rest.trim_start();
                if rest_trimmed.starts_with('(') {
                    for (_, lit) in quoted_literals(rest_trimmed) {
                        go_spec_insert(&lit, line_no, out);
                    }
                    if !rest_trimmed.contains(')') {
                        in_block = true;
                    }
                } else if let Some((_, lit)) = quoted_literals(rest_trimmed).into_iter().next() {
                    go_spec_insert(&lit, line_no, out);
                }
            }
        } else {
            for (_, lit) in quoted_literals(clean) {
                go_spec_insert(&lit, line_no, out);
            }
            if t.contains(')') {
                in_block = false;
            }
        }
    }
}

/// Extract import records from source text, deduplicated per `(line, spec)` and ordered by `(line, spec)`.
pub fn extract_imports_from_text(path: &str, text: &str) -> Vec<FileImport> {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut out = BTreeSet::new();
    match ext.as_str() {
        "rs" => extract_rust_imports(text, &mut out),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" => extract_ts_imports(text, &mut out),
        "py" => extract_py_imports(text, &mut out),
        "go" => extract_go_imports(text, &mut out),
        _ => return Vec::new(),
    }
    out.into_iter()
        .map(|(line, spec)| FileImport {
            src_path: path.replace('\\', "/"),
            line,
            spec,
        })
        .collect()
}

pub(crate) fn compute_file_imports(
    root: &Path,
    paths: &[String],
) -> Result<Vec<FileImport>, ForgeError> {
    let mut out = Vec::new();
    for path in paths {
        if let Some(text) = crate::source::read_source(root, path)? {
            out.extend(extract_imports_from_text(path, &text));
        }
    }
    Ok(out)
}
