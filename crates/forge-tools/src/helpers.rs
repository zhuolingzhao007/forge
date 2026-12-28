use super::*;

pub(crate) fn truncate_output_limit(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut start = text.len() - limit;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

pub(crate) fn truncate_output(text: &str) -> String {
    truncate_output_limit(text, 8000)
}

pub(crate) fn truncate_utf8_bytes(text: &mut String, limit: usize) {
    if text.len() <= limit {
        return;
    }
    let mut cut = limit;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
}

pub(crate) fn truncate_chars(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(limit).collect::<String>())
    }
}

pub(crate) fn read_text(path: &Path) -> Result<String, ToolFailure> {
    std::fs::read_to_string(path)
        .map_err(|e| ToolFailure::new("NOT_TEXT", format!("cannot read {} as UTF-8 text: {e}", path.display())))
}

pub(crate) fn hash_text(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

pub(crate) fn unified_diff(path: &str, old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header(path, path)
        .to_string()
}

pub(crate) fn search_terms(query: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut chars = query.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.peek().copied() {
                Some('|') => {
                    chars.next();
                    let trimmed = current.trim();
                    if !trimmed.is_empty() {
                        parts.push(trimmed.to_string());
                    }
                    current.clear();
                }
                Some('t') => {
                    chars.next();
                    current.push('\t');
                }
                Some('\\') => {
                    chars.next();
                    current.push('\\');
                }
                _ => current.push(c),
            }
        } else if c == '|' {
            let trimmed = current.trim();
            if !trimmed.is_empty() {
                parts.push(trimmed.to_string());
            }
            current.clear();
        } else {
            current.push(c);
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_string());
    }
    if parts.is_empty() {
        vec![query.to_string()]
    } else {
        parts
    }
}

pub(crate) fn collect_files(root: &Path, base: &Path, out: &mut Vec<String>) {
    if out.len() >= MAX_SCAN_FILES {
        return;
    }
    let Ok(meta) = std::fs::metadata(base) else { return };
    if meta.is_file() {
        if let Ok(rel) = base.strip_prefix(root) {
            out.push(rel.to_string_lossy().into_owned());
        }
        return;
    }
    let Ok(entries) = std::fs::read_dir(base) else { return };
    let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    let mut entries = BTreeMap::new();
    for path in paths {
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            entries.insert(name.to_string(), path);
        }
    }
    for (name, path) in entries {
        if out.len() >= MAX_SCAN_FILES {
            break;
        }
        if path.is_symlink() {
            continue;
        }
        if path.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            collect_files(root, &path, out);
        } else {
            if is_skipped_file(&name) {
                continue;
            }
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
}

pub(crate) struct SliceText {
    pub(crate) body: String,
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) total_lines: usize,
    pub(crate) truncated: bool,
    pub(crate) capped: bool,
}

pub(crate) fn slice_text(
    text: &str,
    offset: Option<usize>,
    limit: Option<usize>,
    default_max_lines: usize,
    max_chars: usize,
) -> SliceText {
    let lines: Vec<&str> = text.lines().collect();
    let total_lines = lines.len();
    let default_range = offset.is_none() && limit.is_none();
    let start = offset.unwrap_or(1).max(1);
    let from = (start - 1).min(lines.len());
    let requested = limit.unwrap_or_else(|| lines.len().saturating_sub(from));
    let take = if default_range { requested.min(default_max_lines) } else { requested.max(1) };
    let mut body = String::new();
    let mut end_line = start.saturating_sub(1);
    let mut used_chars = 0usize;
    let mut capped = false;
    for (idx, line) in lines.iter().enumerate().skip(from).take(take) {
        let line_no = idx + 1;
        let sep = usize::from(!body.is_empty());
        let chars = line.chars().count();
        if used_chars + sep + chars <= max_chars {
            if sep == 1 {
                body.push('\n');
            }
            body.push_str(line);
            used_chars += sep + chars;
            end_line = line_no;
        } else {
            let remaining = max_chars.saturating_sub(used_chars + sep);
            if remaining > 0 {
                if sep == 1 {
                    body.push('\n');
                }
                body.extend(line.chars().take(remaining));
                end_line = line_no;
            }
            capped = true;
            break;
        }
    }
    let truncated = end_line < total_lines || capped;
    SliceText { body, start_line: start, end_line, total_lines, truncated, capped }
}

pub(crate) fn slice_metadata(
    rel: &str,
    bytes: u64,
    hash: &str,
    slice: &SliceText,
    offset: Option<usize>,
    limit: Option<usize>,
    max_chars: usize,
) -> Value {
    let mut metadata = json!({
        "path": rel,
        "bytes": bytes,
        "sha256": hash,
        "hashAlgorithm": "blake3",
        "totalLines": slice.total_lines,
    });
    if offset.is_some() || limit.is_some() || slice.truncated || slice.capped {
        metadata["startLine"] = json!(slice.start_line);
        metadata["endLine"] = json!(slice.end_line);
        metadata["truncated"] = json!(slice.truncated);
        if slice.truncated || slice.capped {
            metadata["nextOffset"] = json!(slice.end_line + 1);
        }
    }
    if slice.capped {
        metadata["charCapped"] = json!(true);
        metadata["maxChars"] = json!(max_chars);
    }
    metadata
}

pub(crate) fn read_key(session_id: &str, tool: &str, rel: &str, offset: Option<usize>, limit: Option<usize>) -> String {
    format!("{session_id}|{tool}|{rel}|{offset:?}|{limit:?}")
}

pub(crate) fn file_language(rel: &str) -> Option<&'static str> {
    let ext = std::path::Path::new(rel).extension().and_then(|e| e.to_str())?;
    Some(match ext {
        "rs" => "rust",
        "ts" | "tsx" => "typescript",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "py" => "python",
        "go" => "go",
        "swift" => "swift",
        "kt" | "kts" => "kotlin",
        "java" => "java",
        "toml" => "toml",
        "json" | "jsonl" => "json",
        "md" => "markdown",
        _ => return None,
    })
}

pub(crate) fn inspect_json(value: &Value) -> String {
    serde_json::to_string_pretty(value).unwrap_or_else(|_| value.to_string())
}

pub(crate) fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

pub(crate) fn json_len(value: &Value) -> Option<usize> {
    match value {
        Value::Array(items) => Some(items.len()),
        Value::Object(map) => Some(map.len()),
        Value::String(s) => Some(s.chars().count()),
        _ => None,
    }
}

pub(crate) fn json_preview(value: &Value, max_chars: usize) -> String {
    let raw = match value {
        Value::String(s) => format!("\"{s}\""),
        Value::Array(items) => format!("[array len={}]", items.len()),
        Value::Object(map) => {
            let keys: Vec<&str> = map.keys().take(6).map(|k| k.as_str()).collect();
            format!("{{object keys=[{}]{}}}", keys.join(", "), if map.len() > 6 { ", …" } else { "" })
        }
        other => other.to_string(),
    };
    if raw.chars().count() <= max_chars {
        raw
    } else {
        let mut out: String = raw.chars().take(max_chars).collect();
        out.push('…');
        out
    }
}

pub(crate) fn collect_json_matches(
    value: &Value,
    pointer: &str,
    query_lower: &str,
    out: &mut Vec<Value>,
    limit: usize,
    truncated: &mut bool,
) {
    if out.len() >= limit {
        *truncated = true;
        return;
    }
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if out.len() >= limit {
                    *truncated = true;
                    return;
                }
                let child_pointer = format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1"));
                if key.to_lowercase().contains(query_lower) {
                    out.push(json!({"pointer": child_pointer, "match": "key", "value": json_preview(child, 240)}));
                }
                collect_json_matches(child, &child_pointer, query_lower, out, limit, truncated);
            }
        }
        Value::Array(items) => {
            for (idx, child) in items.iter().enumerate() {
                if out.len() >= limit {
                    *truncated = true;
                    return;
                }
                collect_json_matches(child, &format!("{pointer}/{idx}"), query_lower, out, limit, truncated);
            }
        }
        Value::String(s) => {
            if s.to_lowercase().contains(query_lower) {
                out.push(json!({"pointer": pointer, "match": "value", "value": json_preview(value, 240)}));
            }
        }
        Value::Number(_) | Value::Bool(_) | Value::Null => {
            let text = value.to_string();
            if text.to_lowercase().contains(query_lower) {
                out.push(json!({"pointer": pointer, "match": "value", "value": text}));
            }
        }
    }
}

pub(crate) fn symbol_end_line(text: &str, start_line: usize, language: Option<&str>) -> usize {
    let lines: Vec<&str> = text.lines().collect();
    if start_line == 0 || start_line > lines.len() {
        return start_line;
    }
    let start_idx = start_line - 1;
    if language == Some("python") {
        let base_indent = lines[start_idx].chars().take_while(|c| c.is_whitespace()).count();
        let mut end = start_line;
        for (idx, line) in lines.iter().enumerate().skip(start_idx + 1) {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let indent = line.chars().take_while(|c| c.is_whitespace()).count();
            if indent <= base_indent {
                break;
            }
            end = idx + 1;
        }
        return end;
    }
    let mut depth = 0i32;
    let mut seen_open = false;
    for (idx, line) in lines.iter().enumerate().skip(start_idx) {
        let mut in_string: Option<char> = None;
        let mut prev = '\0';
        for ch in line.chars() {
            if let Some(quote) = in_string {
                if ch == quote && prev != '\\' {
                    in_string = None;
                }
            } else if ch == '"' || ch == '\'' {
                in_string = Some(ch);
            } else if ch == '{' {
                depth += 1;
                seen_open = true;
            } else if ch == '}' {
                depth -= 1;
                if seen_open && depth <= 0 {
                    return idx + 1;
                }
            } else if ch == ';' && !seen_open && depth == 0 {
                return idx + 1;
            }
            prev = ch;
        }
        if idx > start_idx + 400 {
            return idx + 1;
        }
    }
    if seen_open {
        lines.len()
    } else {
        start_line
    }
}

pub(crate) fn is_public_declaration(trimmed: &str, language: Option<&str>, raw: &str) -> bool {
    if trimmed.is_empty() || trimmed.starts_with("//") || trimmed.starts_with('#') || trimmed.starts_with('*') {
        return false;
    }
    match language {
        Some("rust") => trimmed.starts_with("pub ") || trimmed.starts_with("pub(crate) "),
        Some("typescript") | Some("javascript") => trimmed.starts_with("export "),
        Some("swift") => trimmed.starts_with("public ") || trimmed.starts_with("open "),
        Some("python") => {
            let indent = raw.chars().take_while(|c| c.is_whitespace()).count();
            if indent != 0 {
                return false;
            }
            let rest = trimmed.strip_prefix("async ").unwrap_or(trimmed);
            if let Some(after) = rest.strip_prefix("def ").or_else(|| rest.strip_prefix("class ")) {
                !after.starts_with('_')
            } else {
                false
            }
        }
        Some("go") => {
            if let Some(rest) = trimmed.strip_prefix("func ").or_else(|| trimmed.strip_prefix("type ")) {
                let name = rest.trim_start_matches('(').trim_start_matches('*');
                name.chars().next().map(|c| c.is_uppercase()).unwrap_or(false)
            } else {
                false
            }
        }
        Some("kotlin") | Some("java") => {
            trimmed.starts_with("public ") || trimmed.starts_with("open ") || trimmed.starts_with("class ") && trimmed.contains("public")
        }
        _ => false,
    }
}

pub(crate) fn list_dir_relative(base: &Path, limit: usize) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
        if out.len() >= limit {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for path in paths {
            if out.len() >= limit {
                break;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if SKIP_DIRS.contains(&name) || name.starts_with('.') {
                    continue;
                }
                walk(base, &path, out, limit);
            } else if !is_skipped_file(name) {
                if let Ok(rel) = path.strip_prefix(base) {
                    out.push(rel.to_string_lossy().into_owned());
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(base, base, &mut out, limit);
    out.sort();
    out
}
