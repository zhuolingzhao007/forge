use crate::truncate_chars;
use forge_context::ContextItem;
use std::path::Path;
use forge_application::workspaces::read_project_text;

pub(crate) use forge_application::workspaces::RULE_PATHS as INSTRUCTION_FILES;
pub(crate) const MAX_INSTRUCTION_FILE_CHARS: usize = 8000;
pub(crate) const MAX_INSTRUCTION_TOTAL_CHARS: usize = 16000;
const NESTED_INSTRUCTION_FILES: [&str; 2] = ["AGENTS.md", "CLAUDE.md"];
const SKIP_INSTRUCTION_DIRS: [&str; 12] = [
    ".git", ".agent", ".claude", "node_modules", "target", "dist", "build", "vendor", "out", ".next", ".nsh", ".codegraph",
];
const MAX_NESTED_INSTRUCTION_FILES: usize = 60;
const MAX_NESTED_DEPTH: usize = 6;
pub(crate) const MAX_NESTED_FILE_CHARS: usize = 3000;
pub(crate) const MAX_NESTED_TOTAL_CHARS: usize = 6000;
const MAX_NESTED_INDEX_CHARS: usize = 1200;
const MAX_RELEVANT_PATHS: usize = 30;

/// One project rule file as loaded into prompt context (what was kept and
/// how it was shortened).
#[derive(Debug, Clone)]
pub(crate) struct InstructionFileStatus {
    pub name: String,
    pub total_chars: usize,
    pub injected_chars: usize,
    pub truncated: bool,
    pub mode: &'static str,
    pub indexed_entries: usize,
    pub recent_entries: usize,
    pub content: String,
}

fn truncate_keep_ends(text: &str, max_chars: usize) -> (String, bool) {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        return (text.to_string(), false);
    }
    let marker = format!("\n…（中间省略约 {} 字符，保留开头与最新内容）…\n", chars.len().saturating_sub(max_chars));
    let marker_len = marker.chars().count();
    if max_chars <= marker_len + 200 {
        let head: String = chars.iter().take(max_chars.saturating_sub(1)).collect();
        return (format!("{head}…"), true);
    }
    let budget = max_chars - marker_len;
    let head_len = (budget * 30 / 100).max(1);
    let tail_len = budget - head_len;
    let head: String = chars[..head_len].iter().collect();
    let tail: String = chars[chars.len() - tail_len..].iter().collect();
    (format!("{head}{marker}{tail}"), true)
}

#[derive(Debug, Clone)]
struct MemoryEntry {
    section: String,
    text: String,
}

/// Split a `.agent/memory.md` document into its bullet entries (one per `- `
/// line; indented continuation lines stay with their entry).
fn parse_memory_entries(text: &str) -> Vec<MemoryEntry> {
    let mut entries: Vec<MemoryEntry> = Vec::new();
    let mut section = String::new();
    for raw in text.lines() {
        let line = raw.trim_end();
        let trimmed = line.trim();
        if let Some(rest) = line.strip_prefix("## ") {
            section = rest.trim().to_string();
            continue;
        }
        if line.starts_with("- ") {
            entries.push(MemoryEntry { section: section.clone(), text: line.trim().to_string() });
        } else if !trimmed.is_empty() && raw.starts_with("  ") {
            if let Some(last) = entries.last_mut() {
                last.text.push('\n');
                last.text.push_str(trimmed);
            }
        }
    }
    entries
}

fn memory_entry_summary(entry: &MemoryEntry, max_chars: usize) -> String {
    let body = entry.text.trim_start_matches("- ").trim();
    let body = match body.find(']') {
        Some(idx) if body.starts_with('[') => body[idx + 1..].trim(),
        _ => body,
    };
    let body = body.split("来源：").next().unwrap_or(body).trim();
    let single = body.replace('\n', " ").replace('`', "");
    let summary = truncate_chars(&single, max_chars);
    if single.chars().count() > max_chars {
        format!("{summary}…")
    } else {
        summary
    }
}

/// Injection for an oversized `.agent/memory.md`: an index summary of every
/// entry plus the newest entries in full (within `max_chars`). Older entries
/// stay on disk for on-demand `read_file` / `@.agent/memory.md` reads.
/// Returns `(content, indexed_entries, recent_entries)` or `None` when the
/// file has no bullet entries (caller falls back to head+tail truncation).
fn memory_index_injection(text: &str, max_chars: usize) -> Option<(String, usize, usize)> {
    let entries = parse_memory_entries(text);
    if entries.is_empty() {
        return None;
    }
    let count = entries.len();
    let reserve = 340usize.min(max_chars / 4);
    let usable = max_chars.saturating_sub(reserve);
    let index_cap = usable * 45 / 100;

    // Build an index; shrink summaries until all entries fit the index budget.
    let mut index_lines: Vec<String> = Vec::new();
    for width in [36usize, 28, 20, 14] {
        let mut lines = Vec::with_capacity(count);
        for (idx, entry) in entries.iter().enumerate() {
            let summary = memory_entry_summary(entry, width);
            let section = if entry.section.is_empty() {
                String::new()
            } else {
                format!("[{}] ", entry.section)
            };
            lines.push(format!("{}. {section}{summary}", idx + 1));
        }
        let total: usize = lines.iter().map(|line| line.chars().count() + 1).sum();
        index_lines = lines;
        if total <= index_cap {
            break;
        }
    }
    let mut index_text = String::new();
    let mut listed = 0usize;
    for line in &index_lines {
        let next = line.chars().count() + 1;
        if index_text.chars().count() + next > index_cap && listed > 0 {
            break;
        }
        index_text.push_str(line);
        index_text.push('\n');
        listed += 1;
    }
    if listed < count {
        let note = format!("…另有 {} 条旧记忆未列入索引，请直接查看 .agent/memory.md\n", count - listed);
        if index_text.chars().count() + note.chars().count() > index_cap {
            let keep = index_cap.saturating_sub(note.chars().count());
            index_text = truncate_chars(&index_text, keep);
        }
        index_text.push_str(&note);
    }

    // Inline the newest entries in full while they fit the remaining budget.
    let recent_cap = usable.saturating_sub(index_text.chars().count());
    let mut selected: Vec<&MemoryEntry> = Vec::new();
    let mut used = 0usize;
    for entry in entries.iter().rev() {
        let len = entry.text.chars().count() + 2;
        if selected.is_empty() {
            selected.push(entry);
            used = len.min(recent_cap);
            if len > recent_cap {
                break;
            }
        } else if used + len <= recent_cap {
            used += len;
            selected.push(entry);
        } else {
            break;
        }
    }
    selected.reverse();
    let recent_count = selected.len();

    let header = format!(
        "Project memory (.agent/memory.md): {count} entries. The index lists every entry; only the {recent_count} newest entries are inlined in full below. Older entries are NOT included — call read_file on .agent/memory.md (use offset/limit) or reference @.agent/memory.md when you need them.\n\n### Memory index\n"
    );
    let mut out = String::new();
    out.push_str(&header);
    out.push_str(&index_text);
    out.push_str("\n### Recent memory entries (full, newest last)\n");
    for (idx, entry) in selected.iter().enumerate() {
        if idx == 0 && recent_count == 1 && entry.text.chars().count() > recent_cap {
            let cut = truncate_chars(&entry.text, recent_cap.saturating_sub(1));
            out.push_str(&cut);
            out.push('…');
        } else {
            out.push_str(&entry.text);
        }
        out.push_str("\n\n");
    }
    let mut content = out.trim_end().to_string();
    if content.chars().count() > max_chars {
        let cut = truncate_chars(&content, max_chars.saturating_sub(1));
        content = format!("{cut}…");
    }
    Some((content, count, recent_count))
}


/// Removes HTML comments, trailing whitespace, repeated lines and excess blank lines.
fn strip_instruction_noise(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    let mut lines: Vec<String> = Vec::new();
    let mut blank = 0usize;
    for line in out.replace("\r\n", "\n").split('\n') {
        let l = line.trim_end();
        if l.trim().is_empty() {
            blank += 1;
            if blank <= 2 {
                lines.push(String::new());
            }
            continue;
        }
        blank = 0;
        if lines.last().map(|prev| prev == l).unwrap_or(false) {
            continue;
        }
        lines.push(l.to_string());
    }
    while lines.last().map(|l| l.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines.join("\n")
}

fn is_normative_line(line: &str) -> bool {
    let l = line.trim_start();
    if l.starts_with('#') {
        return true;
    }
    let low = l.to_lowercase();
    [
        "must", "should", "never", "do not", "don't", "always", "required", "禁止", "必须", "不要", "不能", "务必",
        "注意", "一律", "严禁", "约定", "不得",
    ]
    .iter()
    .any(|k| low.contains(k))
}

/// Fits a rule file into `limit` chars: normalized text when it fits, otherwise
/// headings + normative lines (MUST/should/禁止/必须…) with omission markers, and
/// finally head/tail truncation as a fallback.
pub(crate) fn smart_compress_rules(text: &str, limit: usize) -> (String, bool, &'static str) {
    let cleaned = strip_instruction_noise(text);
    let trimmed = cleaned.trim();
    if trimmed.chars().count() <= limit {
        return (trimmed.to_string(), false, "full");
    }
    let lines: Vec<&str> = trimmed.split('\n').collect();
    let mut picked: Vec<(usize, &str)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        if i == 0 || is_normative_line(line) {
            picked.push((i, line));
        }
    }
    let mut built = String::new();
    let mut last_idx: Option<usize> = None;
    let mut omitted = 0usize;
    for (i, line) in &picked {
        if let Some(prev) = last_idx {
            if *i > prev + 1 {
                omitted += *i - prev - 1;
            }
        }
        let sep = if omitted > 0 {
            format!("\n…（省略 {omitted} 行）…\n")
        } else if !built.is_empty() {
            "\n".to_string()
        } else {
            String::new()
        };
        let candidate = built.chars().count() + sep.chars().count() + line.chars().count();
        if candidate > limit {
            break;
        }
        built.push_str(&sep);
        built.push_str(line);
        omitted = 0;
        last_idx = Some(*i);
    }
    if last_idx.is_some() && built.chars().count() > limit / 3 {
        return (built, true, "compressed");
    }
    let (content, _) = truncate_keep_ends(trimmed, limit);
    (content, true, "head_tail")
}

fn discover_nested_instruction_files(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    fn walk(root: &Path, dir: &Path, depth: usize, out: &mut Vec<String>) {
        if out.len() >= MAX_NESTED_INSTRUCTION_FILES {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut items: Vec<_> = entries.flatten().collect();
        items.sort_by_key(|e| e.file_name());
        for entry in items {
            if out.len() >= MAX_NESTED_INSTRUCTION_FILES {
                break;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                if depth >= MAX_NESTED_DEPTH {
                    continue;
                }
                if name.starts_with('.') || SKIP_INSTRUCTION_DIRS.contains(&name.as_str()) {
                    continue;
                }
                walk(root, &path, depth + 1, out);
            } else if ft.is_file() && depth > 0 && NESTED_INSTRUCTION_FILES.contains(&name.as_str()) {
                if let Ok(rel) = path.strip_prefix(root) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    if !out.contains(&rel) {
                        out.push(rel);
                    }
                }
            }
        }
    }
    walk(root, root, 0, &mut out);
    out.sort_by(|a, b| a.matches('/').count().cmp(&b.matches('/').count()).then(a.cmp(b)));
    out
}

/// Converts a scope/glob or file path into the most specific directory prefix
/// used to match nested instruction files.
pub(crate) fn normalize_relevant_path(raw: &str) -> String {
    let mut base = raw
        .trim()
        .trim_start_matches('@')
        .trim_start_matches("./")
        .replace('\\', "/");
    let had_glob = base.contains('*') || base.contains('?') || base.contains('{');
    if let Some(i) = base.find(['*', '?', '{']) {
        base = base[..i].to_string();
    }
    let base = base.trim_end_matches('/');
    if base.is_empty() {
        return String::new();
    }
    let last = base.rsplit('/').next().unwrap_or(base);
    if !had_glob && (last.contains('.') || last.ends_with(".md")) {
        return match base.rfind('/') {
            Some(i) => base[..i].to_string(),
            None => String::new(),
        };
    }
    base.to_string()
}

fn nested_matches(nested_rel: &str, relevant: &[String]) -> bool {
    let Some(i) = nested_rel.rfind('/') else { return false };
    let dir = &nested_rel[..i];
    if dir.is_empty() {
        return false;
    }
    relevant.iter().any(|rel| {
        let r = rel.trim().trim_start_matches("./").trim_end_matches('/');
        r == dir || r.starts_with(&format!("{dir}/"))
    })
}

/// Extracts file/directory-like tokens (including `@path`) from free text.
pub(crate) fn extract_relevant_paths(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split(|c: char| {
        c.is_whitespace()
            || matches!(
                c,
                ',' | ';' | '，' | '。' | '；' | '（' | '）' | '(' | ')' | '"' | '\'' | '`' | '[' | ']' | '<' | '>' | '：' | ':'
            )
    }) {
        let tok = raw.trim_matches(|c: char| matches!(c, '.' | '!' | '?'));
        if tok.is_empty() || tok.len() > 200 {
            continue;
        }
        let t = tok.strip_prefix('@').unwrap_or(tok);
        let looks_path = t.contains('/')
            || t.ends_with(".md")
            || t.ends_with(".ts")
            || t.ends_with(".tsx")
            || t.ends_with(".rs")
            || t.ends_with(".py")
            || t.ends_with(".json")
            || t.ends_with(".swift");
        if looks_path && !out.iter().any(|x| x == t) {
            out.push(t.to_string());
            if out.len() >= MAX_RELEVANT_PATHS {
                break;
            }
        }
    }
    out
}

pub(crate) fn workspace_instruction_files(root: &Path) -> Vec<InstructionFileStatus> {
    workspace_instruction_files_for(root, &[])
}

/// Loads root rule files plus nested AGENTS.md/CLAUDE.md selected by relevance.
/// Root files are loaded first; nested files are limited to relevant directory
/// ancestors (or the shallowest few when no paths are known), each compressed
/// into at most MAX_NESTED_FILE_CHARS and MAX_NESTED_TOTAL_CHARS total.
pub(crate) fn workspace_instruction_files_for(root: &Path, relevant_paths: &[String]) -> Vec<InstructionFileStatus> {
    let Ok(root) = root.canonicalize() else { return Vec::new() };
    let root = root.as_path();
    let mut out: Vec<InstructionFileStatus> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut total = 0usize;

    for rel in INSTRUCTION_FILES {
        let Ok(text) = read_project_text(&root.join(rel)) else { continue };
        let trimmed = text.trim();
        if trimmed.is_empty() || seen.iter().any(|existing| existing == trimmed) {
            continue;
        }
        seen.push(trimmed.to_string());
        let remaining = MAX_INSTRUCTION_TOTAL_CHARS.saturating_sub(total);
        if remaining == 0 {
            break;
        }
        let limit = MAX_INSTRUCTION_FILE_CHARS.min(remaining);
        let total_chars = trimmed.chars().count();
        let (content, injected_chars, truncated, mode, indexed_entries, recent_entries) = if rel == ".agent/memory.md" {
            if total_chars <= limit {
                (trimmed.to_string(), total_chars, false, "full", 0usize, 0usize)
            } else if let Some((content, indexed, recent)) = memory_index_injection(trimmed, limit) {
                let n = content.chars().count();
                (content, n, true, "index_recent", indexed, recent)
            } else {
                let (content, _) = truncate_keep_ends(trimmed, limit);
                let n = content.chars().count();
                (content, n, true, "head_tail", 0usize, 0usize)
            }
        } else {
            let (content, truncated, mode) = smart_compress_rules(trimmed, limit);
            let n = content.chars().count();
            (content, n, truncated, mode, 0usize, 0usize)
        };
        total += injected_chars;
        out.push(InstructionFileStatus {
            name: rel.to_string(),
            total_chars,
            injected_chars,
            truncated,
            mode,
            indexed_entries,
            recent_entries,
            content,
        });
    }

    let nested = discover_nested_instruction_files(root);
    if nested.is_empty() {
        return out;
    }
    let relevant: Vec<String> = relevant_paths
        .iter()
        .map(|p| normalize_relevant_path(p))
        .filter(|p| !p.is_empty())
        .collect();
    let selected: Vec<String> = if relevant.is_empty() {
        nested.iter().take(3).cloned().collect()
    } else {
        nested.iter().filter(|n| nested_matches(n, &relevant)).cloned().collect()
    };
    let mut nested_total = 0usize;
    for rel in selected {
        if total >= MAX_INSTRUCTION_TOTAL_CHARS || nested_total >= MAX_NESTED_TOTAL_CHARS {
            break;
        }
        let Ok(text) = read_project_text(&root.join(&rel)) else { continue };
        let trimmed = strip_instruction_noise(&text);
        let trimmed = trimmed.trim();
        if trimmed.is_empty() || seen.iter().any(|existing| existing == trimmed) {
            continue;
        }
        seen.push(trimmed.to_string());
        let remaining = MAX_INSTRUCTION_TOTAL_CHARS
            .saturating_sub(total)
            .min(MAX_NESTED_TOTAL_CHARS.saturating_sub(nested_total));
        let limit = MAX_NESTED_FILE_CHARS.min(remaining);
        if limit == 0 {
            break;
        }
        let total_chars = text.trim().chars().count();
        let (content, truncated, mode) = smart_compress_rules(trimmed, limit);
        let injected_chars = content.chars().count();
        total += injected_chars;
        nested_total += injected_chars;
        out.push(InstructionFileStatus {
            name: rel,
            total_chars,
            injected_chars,
            truncated,
            mode,
            indexed_entries: 0,
            recent_entries: 0,
            content,
        });
    }
    out
}

/// Compact index of nested instruction files so agents can read the full file
/// on demand instead of loading every directory's rules upfront.
pub(crate) fn nested_instruction_index(root: &Path) -> Option<String> {
    let root = root.canonicalize().ok()?;
    let nested = discover_nested_instruction_files(&root);
    if nested.is_empty() {
        return None;
    }
    let mut text = String::from("Other nested AGENTS.md / CLAUDE.md files (use read_file when working in those directories):\n");
    let mut count = 0usize;
    for rel in nested {
        let title = read_project_text(&root.join(&rel))
            .ok()
            .and_then(|t| t.lines().find(|l| !l.trim().is_empty()).map(|l| l.trim().chars().take(70).collect::<String>()))
            .unwrap_or_default();
        let line = if title.is_empty() {
            format!("- {rel}\n")
        } else {
            format!("- {rel} — {title}\n")
        };
        if text.chars().count() + line.chars().count() > MAX_NESTED_INDEX_CHARS {
            break;
        }
        text.push_str(&line);
        count += 1;
    }
    if count == 0 {
        None
    } else {
        Some(text)
    }
}

/// Project rule files injected into agent system prompts so workspace conventions
/// (AGENTS.md / CLAUDE.md / .agent/memory.md) apply without the user restating them.
#[cfg(test)]
pub(crate) fn workspace_instructions(root: &Path) -> Vec<(String, String)> {
    workspace_instruction_files(root)
        .into_iter()
        .map(|file| (file.name, file.content))
        .collect()
}

#[cfg(test)]
pub(crate) fn project_instruction_items(root: &Path, priority: u32) -> Vec<ContextItem> {
    workspace_instructions(root)
        .into_iter()
        .map(|(name, content)| {
            ContextItem::new(
                &format!("project-instructions:{name}"),
                "instruction",
                format!("Project instructions from {name} (follow them unless the user overrides):\n{content}"),
                priority,
                1.0,
                true,
            )
        })
        .collect()
}

/// Prompt-aware variant: selects nested instruction files in directories related
/// to paths mentioned by the user, and adds an on-demand index of the rest.
pub(crate) fn project_instruction_items_for(root: &Path, prompt: &str, priority: u32) -> Vec<ContextItem> {
    let relevant = extract_relevant_paths(prompt);
    let mut items: Vec<ContextItem> = workspace_instruction_files_for(root, &relevant)
        .into_iter()
        .map(|file| {
            ContextItem::new(
                &format!("project-instructions:{}", file.name),
                "instruction",
                format!("Project instructions from {} (follow them unless the user overrides):\n{}", file.name, file.content),
                priority,
                1.0,
                true,
            )
        })
        .collect();
    if let Some(index) = nested_instruction_index(root) {
        items.push(ContextItem::new(
            "project-instructions-index",
            "reference",
            index,
            priority.saturating_sub(5),
            0.85,
            false,
        ));
    }
    items
}

