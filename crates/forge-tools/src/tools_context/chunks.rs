//! Pure text helpers for Context Mode: chunking, snippets and query term parsing.

use super::*;

pub(super) fn take_utf8_prefix(text: &str, limit: usize) -> &str {
    if text.len() <= limit {
        return text;
    }
    let mut cut = limit;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    &text[..cut]
}

pub(super) fn cap_result(mut text: String) -> String {
    if text.len() > CONTEXT_RESULT_CAP {
        truncate_utf8_bytes(&mut text, CONTEXT_RESULT_CAP);
        text.push_str("\n… [truncated; narrow the query or use ctx_search with a label/limit]");
    }
    text
}

fn markdown_heading(line: &str) -> bool {
    let trimmed = line.trim_start();
    let hashes = trimmed.chars().take_while(|c| *c == '#').count();
    (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ')
}

/// Returns `(fence_char, fence_len)` when the line opens or closes a Markdown code fence.
fn fence_marker(line: &str) -> Option<(char, usize)> {
    let trimmed = line.trim_start();
    let ch = trimmed.chars().next()?;
    if ch != '`' && ch != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|c| *c == ch).count();
    if count >= 3 {
        Some((ch, count))
    } else {
        None
    }
}

/// Splits text into chunks of at most `max_bytes`, keeping line boundaries when possible.
/// Markdown headings start a new chunk and fenced code blocks stay whole unless they exceed the cap
/// (a split code block repeats its opening fence line in the continuation chunk).
/// Returns `(start_line, chunk_text)` with 1-based line numbers.
pub(crate) fn chunk_text(text: &str, max_bytes: usize) -> Vec<(usize, String)> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut chunks: Vec<(usize, String)> = Vec::new();
    let mut current = String::new();
    let mut current_line = 1usize;
    let mut fence: Option<(char, usize, String)> = None;
    for (index, line) in text.split_inclusive('\n').enumerate() {
        let line_no = index + 1;
        let marker = fence_marker(line);
        let heading = fence.is_none() && markdown_heading(line);
        if heading && !current.is_empty() {
            chunks.push((current_line, std::mem::take(&mut current)));
        }
        if line.len() > max_bytes {
            if !current.is_empty() {
                chunks.push((current_line, std::mem::take(&mut current)));
            }
            let mut piece = String::new();
            let mut piece_bytes = 0usize;
            for ch in line.chars() {
                let len = ch.len_utf8();
                if piece_bytes > 0 && piece_bytes + len > max_bytes {
                    chunks.push((line_no, std::mem::take(&mut piece)));
                    piece_bytes = 0;
                }
                piece.push(ch);
                piece_bytes += len;
            }
            if !piece.is_empty() {
                chunks.push((line_no, piece));
            }
            current_line = line_no + 1;
            if let Some((mc, ml)) = marker {
                match &fence {
                    None => fence = Some((mc, ml, line.to_string())),
                    Some((fc, fl, _)) if *fc == mc && ml >= *fl => fence = None,
                    _ => {}
                }
            }
            continue;
        }
        if !current.is_empty() && current.len() + line.len() > max_bytes {
            chunks.push((current_line, std::mem::take(&mut current)));
            if let Some((_, _, open)) = &fence {
                if open.len() + line.len() <= max_bytes {
                    current.push_str(open);
                }
            }
            current_line = line_no;
        } else if current.is_empty() {
            current_line = line_no;
        }
        current.push_str(line);
        if let Some((mc, ml)) = marker {
            match &fence {
                None => fence = Some((mc, ml, line.to_string())),
                Some((fc, fl, _)) if *fc == mc && ml >= *fl => fence = None,
                _ => {}
            }
        }
    }
    if !current.is_empty() {
        chunks.push((current_line, current));
    }
    chunks
}

pub(super) fn query_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for raw in query.split_whitespace() {
        let term = raw.trim_matches(|c| c == '"' || c == '\'').trim();
        if term.is_empty() {
            continue;
        }
        if !terms.iter().any(|t| t == term) {
            terms.push(term.to_string());
        }
    }
    terms
}

pub(crate) fn chunk_snippet(
    chunk: &ContextChunkRecord,
    terms: &[String],
    max_matches: usize,
) -> String {
    let lines: Vec<&str> = chunk.content.lines().collect();
    if lines.is_empty() {
        return String::new();
    }
    let lower_terms: Vec<String> = terms.iter().map(|t| t.to_lowercase()).collect();
    let mut hits: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| {
            let lower = line.to_lowercase();
            lower_terms.iter().any(|term| lower.contains(term))
        })
        .map(|(index, _)| index)
        .collect();
    if hits.is_empty() {
        hits.push(0);
    }
    hits.truncate(max_matches);
    let mut wanted: Vec<usize> = Vec::new();
    for hit in hits {
        let start = hit.saturating_sub(1);
        let end = (hit + 1).min(lines.len().saturating_sub(1));
        for index in start..=end {
            if !wanted.contains(&index) {
                wanted.push(index);
            }
        }
    }
    wanted.sort_unstable();
    let mut out = String::new();
    let mut prev: Option<usize> = None;
    for index in wanted {
        if let Some(previous) = prev {
            if index > previous + 1 {
                out.push_str("…\n");
            }
        }
        let line_no = chunk.start_line.max(1) as usize + index;
        out.push_str(&format!("{line_no}: {}\n", lines[index]));
        prev = Some(index);
    }
    let mut trimmed = out.trim_end().to_string();
    if trimmed.len() > CONTEXT_SNIPPET_BYTES {
        truncate_utf8_bytes(&mut trimmed, CONTEXT_SNIPPET_BYTES);
        trimmed.push('…');
    }
    trimmed
}

pub(super) fn format_chunks(
    chunks: &[ContextChunkRecord],
    terms: &[String],
    max_chunks: usize,
) -> String {
    let mut out = String::new();
    for chunk in chunks.iter().take(max_chunks) {
        out.push_str(&format!("## {} · line {}\n", chunk.label, chunk.start_line));
        out.push_str(&chunk_snippet(chunk, terms, 4));
        out.push_str("\n\n");
    }
    out.trim_end().to_string()
}

/// Converts an HTML document into readable plain text for `ctx_index {"url": ...}`:
/// drops script/style blocks, turns headings and list items into Markdown, and decodes common entities.
pub(crate) fn html_to_text(html: &str) -> String {
    let lower = html.to_ascii_lowercase();
    let bytes = html.as_bytes();
    let mut out = String::new();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if lower[i..].starts_with("<!--") {
                if let Some(rel) = lower[i..].find("-->") {
                    i += rel + 3;
                    continue;
                }
                break;
            }
            let Some(rel_end) = lower[i..].find('>') else {
                break;
            };
            let tag_end = i + rel_end;
            let raw_tag = &lower[i + 1..tag_end];
            let closing = raw_tag.starts_with('/');
            let tag_name = raw_tag
                .trim_start_matches('/')
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches('/');
            if !closing && (tag_name == "script" || tag_name == "style") {
                let close = format!("</{tag_name}");
                if let Some(rel_close) = lower[tag_end + 1..].find(&close) {
                    let close_pos = tag_end + 1 + rel_close;
                    if let Some(gt) = lower[close_pos..].find('>') {
                        i = close_pos + gt + 1;
                        continue;
                    }
                }
                break;
            }
            if !closing {
                let heading_level = tag_name
                    .strip_prefix('h')
                    .filter(|rest| rest.len() == 1)
                    .and_then(|rest| rest.chars().next())
                    .filter(|ch| ('1'..='6').contains(ch))
                    .map(|ch| ch as usize - '0' as usize);
                if let Some(level) = heading_level {
                    ensure_newline(&mut out);
                    out.push_str(&"#".repeat(level));
                    out.push(' ');
                } else if tag_name == "title" {
                    ensure_newline(&mut out);
                    out.push_str("# ");
                } else if tag_name == "li" {
                    ensure_newline(&mut out);
                    out.push_str("- ");
                } else if matches!(
                    tag_name,
                    "br" | "p"
                        | "div"
                        | "tr"
                        | "pre"
                        | "blockquote"
                        | "section"
                        | "article"
                        | "header"
                        | "footer"
                        | "table"
                        | "ul"
                        | "ol"
                ) {
                    ensure_newline(&mut out);
                }
            } else if matches!(
                tag_name,
                "p" | "div"
                    | "tr"
                    | "pre"
                    | "blockquote"
                    | "section"
                    | "article"
                    | "header"
                    | "footer"
                    | "table"
                    | "ul"
                    | "ol"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "h4"
                    | "h5"
                    | "h6"
                    | "title"
            ) {
                ensure_newline(&mut out);
            }
            i = tag_end + 1;
            continue;
        }
        if bytes[i] == b'&' {
            let rest = &html[i..];
            let mut matched = None;
            for (entity, ch) in [
                ("&amp;", '&'),
                ("&lt;", '<'),
                ("&gt;", '>'),
                ("&quot;", '"'),
                ("&#39;", '\''),
                ("&apos;", '\''),
                ("&nbsp;", ' '),
            ] {
                if rest.starts_with(entity) {
                    matched = Some((entity.len(), ch));
                    break;
                }
            }
            if let Some((len, ch)) = matched {
                out.push(ch);
                i += len;
                continue;
            }
        }
        let ch = html[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    let lines: Vec<&str> = out
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    lines.join("\n")
}

fn ensure_newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}
