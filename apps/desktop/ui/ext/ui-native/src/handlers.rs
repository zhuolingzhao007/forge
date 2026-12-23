use super::*;
use forge_knowledge::MemoryBriefOptions;

pub(crate) const INSTRUCTION_FILES: [&str; 3] = ["AGENTS.md", "CLAUDE.md", ".agent/memory.md"];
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
    let mut out: Vec<InstructionFileStatus> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut total = 0usize;

    for rel in INSTRUCTION_FILES {
        let Ok(text) = std::fs::read_to_string(root.join(rel)) else { continue };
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
        let Ok(text) = std::fs::read_to_string(root.join(&rel)) else { continue };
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
    let nested = discover_nested_instruction_files(root);
    if nested.is_empty() {
        return None;
    }
    let mut text = String::from("Other nested AGENTS.md / CLAUDE.md files (use read_file when working in those directories):\n");
    let mut count = 0usize;
    for rel in nested {
        let title = std::fs::read_to_string(root.join(&rel))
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
pub(crate) fn workspace_instructions(root: &Path) -> Vec<(String, String)> {
    workspace_instruction_files(root)
        .into_iter()
        .map(|file| (file.name, file.content))
        .collect()
}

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

pub(crate) fn start_run(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
    let raw_prompt = params.get("prompt").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let incoming = attachments::parse_attachments(params.get("attachments"))?;
    if raw_prompt.is_empty() && incoming.is_empty() {
        return Err("prompt is empty".into());
    }
    let prompt = if raw_prompt.is_empty() { "请查看并处理我上传的附件。".to_string() } else { raw_prompt };
    let selected_skills: Vec<String> = params
        .get("skills")
        .and_then(|v| v.as_array())
        .map(|list| {
            let mut out: Vec<String> = Vec::new();
            for item in list {
                if let Some(id) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                    if !out.iter().any(|x| x == id) {
                        out.push(id.to_string());
                    }
                }
            }
            out
        })
        .unwrap_or_default();
    if selected_skills.len() > 8 {
        return Err("一次最多选择 8 个技能".into());
    }
    let context_prefix = params
        .get("contextPrefix")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("")
        .to_string();
    if context_prefix.chars().count() > 8000 {
        return Err("contextPrefix 不能超过 8000 个字符".into());
    }
    let requested_thread = params
        .get("threadId")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    if let Some(thread_id) = &requested_thread {
        if !crate::tasks::is_safe_id(thread_id) {
            return Err("invalid threadId".into());
        }
    }
    let mut model = params.get("model").and_then(|m| {
        let provider = m.get("provider")?.as_str()?.to_string();
        let id = m.get("id")?.as_str()?.to_string();
        Some((provider, id))
    });
    let requested_agent = params
        .get("agent")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !matches!(*s, "auto" | "default"))
        .map(str::to_string);
    let settings = load_ui_settings(data_dir);
    let context_mode = settings.context_mode.unwrap_or(false);
    let default_thinking = settings
        .thinking_level
        .clone()
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into());
    let thinking_level = params
        .get("thinkingLevel")
        .and_then(|v| v.as_str())
        .map(|v| if valid_thinking_level(v) { Ok(v.to_string()) } else { Err(format!("无效的思考程度: {v}")) })
        .transpose()?
        .unwrap_or(default_thinking);
    let requested_policy = params
        .get("approvalPolicy")
        .and_then(|v| v.as_str())
        .map(|p| if valid_approval_policy(p) { Ok(p.to_string()) } else { Err(format!("无效的审批策略: {p}")) })
        .transpose()?;
    let forge = forge_for(data_dir)?;
    if !selected_skills.is_empty() {
        let registry = skills::load_registry(data_dir).unwrap_or_default();
        for id in &selected_skills {
            if registry.get(id).is_none() {
                return Err(format!("技能不存在: {id}"));
            }
        }
    }
    let agent = match &requested_agent {
        Some(id) => {
            let registry = forge.agents();
            let def = registry.get(id).map_err(|e| e.to_string())?;
            if def.status == forge_domain::AgentDefinitionStatus::Archived {
                return Err(format!("agent 已归档: {}", def.id));
            }
            Some(
                registry
                    .revision(def.id.as_str(), def.active_revision)
                    .map_err(|e| e.to_string())?,
            )
        }
        None => None,
    };
    let agent_id_value = agent.as_ref().map(|r| r.agent_id.to_string());
    if model.is_none() {
        if let Some(rev) = &agent {
            if let (Some(provider), Some(model_id)) = (&rev.model_policy.provider, &rev.model_policy.model) {
                if !provider.trim().is_empty()
                    && !model_id.trim().is_empty()
                    && provider != "auto"
                    && model_id != "auto"
                {
                    model = Some((provider.clone(), model_id.clone()));
                }
            }
        }
    }
    let project = forge.projects.open_project(&workspace).map_err(|e| e.to_string())?;
    let mut run = forge
        .runs
        .create_run(&project.id, &prompt, ExecutionStrategy::Focused, RiskLevel::Low, None)
        .map_err(|e| e.to_string())?;
    forge.runs.transition(&mut run, RunStatus::Executing).map_err(|e| e.to_string())?;
    let run_id = run.id.to_string();
    let thread_id = requested_thread.unwrap_or_else(|| run_id.clone());
    if let Err(err) = forge.storage.set_run_thread_id(&run_id, &thread_id) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
        return Err(err.to_string());
    }
    let approval_policy = if let Some(policy) = requested_policy {
        if let Err(err) = save_thread_policy(data_dir, &thread_id, &policy) {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
        policy
    } else {
        load_thread_policy(data_dir, &thread_id)
    };
    let staged = match attachments::stage_attachments(data_dir, &run_id, &incoming) {
        Ok(staged) => staged,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err);
        }
    };
    let model_prompt = if context_prefix.is_empty() {
        format!("{prompt}{}", staged.suffix)
    } else {
        format!(
            "[Forked conversation context — background only, do not repeat it]\n{context_prefix}\n\n[Current user request]\n{prompt}{}",
            staged.suffix
        )
    };
    let session_id = format!("session-{thread_id}");
    let session_dir = data_dir.join("sessions").join(&session_id);
    let restore = has_session_files(&session_dir);
    let recovery_payload = json!({
        "workspace": project.root.clone(),
        "provider": model.as_ref().map(|(provider, _)| provider.clone()),
        "model": model.as_ref().map(|(_, id)| id.clone()),
        "system_prompt": "",
        "read_only": approval_policy == "readonly",
        "ask": approval_policy == "ask",
        "context_mode": context_mode,
        "worktree": false,
        "verify": null,
        "mission": null,
        "agent": agent_id_value.clone(),
        "conversation": null,
        "prompt": prompt.clone(),
        "base_revision": null,
        "start_snapshot_id": null,
        "runtime_bundle_id": null,
    });
    let recovery = forge.recovery();
    if let Err(err) = recovery.start_run(
        &run_id,
        "run",
        Some(&session_id),
        &project.root,
        None,
        0,
        &recovery_payload,
    ) {
        let _ = forge.runs.transition(&mut run, RunStatus::Failed);
        return Err(err.to_string());
    }
    let owner = format!("pid:{}", std::process::id());
    let lease_guard = match recovery.acquire_lease(
        &run_id,
        &owner,
        Some(std::process::id() as i64),
        30_000,
    ) {
        Ok(guard) => guard,
        Err(err) => {
            let _ = forge.runs.transition(&mut run, RunStatus::Failed);
            return Err(err.to_string());
        }
    };
    {
        let mut map = live_map().lock().map_err(|e| e.to_string())?;
        if map.len() > 120 {
            let mut finished: Vec<(String, i64)> = map
                .iter()
                .filter(|(_, l)| !l.running)
                .map(|(id, l)| (id.clone(), l.started_at))
                .collect();
            finished.sort_by_key(|(_, started)| *started);
            for (id, _) in finished.into_iter().take(map.len().saturating_sub(100)) {
                map.remove(&id);
            }
        }
        map.insert(run_id.clone(), LiveRun::new(session_id.clone(), thread_id.clone()));
    }
    let data_dir_c = data_dir.to_path_buf();
    let workspace_c = PathBuf::from(workspace);
    let prompt_c = prompt;
    let model_prompt_c = model_prompt;
    let images_c = staged.images;
    let attachment_meta_c = staged.meta;
    let run_id_c = run_id.clone();
    let project_id_c = project.id.to_string();
    let thread_id_c = thread_id.clone();
    let session_id_c = session_id.clone();
    tokio_rt().spawn(async move {
        run_agent_background(
            data_dir_c,
            project_id_c,
            run_id_c,
            thread_id_c,
            session_id_c,
            workspace_c,
            prompt_c,
            model_prompt_c,
            model,
            restore,
            images_c,
            attachment_meta_c,
            context_mode,
            thinking_level,
            approval_policy,
            agent,
            selected_skills,
            lease_guard,
        )
        .await;
    });
    Ok(json!({"runId": run_id, "threadId": thread_id, "sessionId": session_id}).to_string())
}

pub(crate) async fn run_agent_background(
    data_dir: PathBuf,
    project_id: String,
    run_id: String,
    thread_id: String,
    session_id: String,
    workspace: PathBuf,
    prompt: String,
    model_prompt: String,
    model: Option<(String, String)>,
    restore: bool,
    images: Vec<PromptImage>,
    attachment_meta: Vec<Value>,
    context_mode: bool,
    thinking_level: String,
    approval_policy: String,
    agent: Option<forge_domain::AgentRevision>,
    selected_skills: Vec<String>,
    mut lease_guard: forge_application::RunLeaseGuard,
) {
    let requested_model = model.clone();
    let agent_id_value = agent.as_ref().map(|r| r.agent_id.to_string());
    let selected_skills_payload = selected_skills.clone();
    let generation = lease_guard.generation();
    let owner = lease_guard.owner().to_string();
    let mut used_skills: Vec<String> = Vec::new();
    let result: Result<RunStatus, String> = async {
        let forge = forge_for(&data_dir)?;
        let recovery = forge.recovery();
        let policy = match approval_policy.as_str() {
            "readonly" => WritePolicy::Deny,
            "ask" => WritePolicy::Ask(Arc::new(UiApprovalGate {
                run_id: run_id.clone(),
                data_dir: Some(data_dir.clone()),
                thread_id: Some(thread_id.clone()),
            })),
            _ => WritePolicy::Allow,
        };
        let remembered = approvals::load(&data_dir, &thread_id);
        let sandbox_tier = load_ui_settings(&data_dir)
            .sandbox_tier
            .clone()
            .unwrap_or_else(|| "workspace".into());
        let gateway = Arc::new(
            ToolGateway::new(&workspace, policy)
                .map_err(|e| e.to_string())?
                .with_storage(forge.storage.clone(), Some(forge_domain::RunId::from(run_id.as_str())))
                .with_context_mode(context_mode)
                .with_checkpoint_dir(data_dir.join("checkpoints"))
                .with_mcp_dir(data_dir.clone())
                .with_command_allowlist(remembered.command_prefixes.clone())
                .with_action_allowlist(remembered.actions.clone())
                .with_sandbox_tier(forge_tools::SandboxTier::parse(&sandbox_tier))
                .with_question_gate(Arc::new(UiQuestionGate { run_id: run_id.clone() }))
                .with_plan_gate(Arc::new(UiPlanGate { run_id: run_id.clone() })),
        );
        tool_router().register(&session_id, gateway);
        let invocation_id = format!("invocation-{run_id}");
        let registry = skills::load_registry(&data_dir).unwrap_or_default();
        const BASE_INSTRUCTIONS: &str = "You are Forge's coding agent. Read files before editing; read_file returns a `[metadata]` JSON line whose `sha256` field (BLAKE3, whole file) must be passed verbatim as expected_hash to edit_file/write_file. Never compute hashes externally. Never modify source files through run_command (no python/sed heredocs, redirection or tee): always use edit_file/write_file so write scope, conflict checks and the edit journal apply. Stay inside the workspace. Be efficient: search first and read only relevant line ranges with read_file offset/limit; implement the change and run tests instead of reading unrelated files. For multi-step tasks or changes touching multiple files, call submit_plan first with a concise plan; the user approves or rejects it before you edit, so wait for the result and revise on rejection. Whenever you need to ask the user anything (a clarification, a choice, or confirmation), you MUST call the ask_user tool with a concise question and 2-6 short options — never ask the user in plain text and end your turn; ask_user blocks until the user answers. Do not stop until the requested task is complete. If external tools or resources are needed, discover configured MCP servers with mcp_list_tools / mcp_list_resources, then use mcp_call / mcp_read_resource. Keep answers concise.";
        let mut base_instructions = if context_mode {
            format!("{BASE_INSTRUCTIONS}\n\n{CONTEXT_MODE_INSTRUCTIONS}")
        } else {
            BASE_INSTRUCTIONS.to_string()
        };
        if let Some(rev) = &agent {
            if !rev.instructions.trim().is_empty() {
                base_instructions = format!("{}\n\n{}", rev.instructions.trim(), base_instructions);
            }
        }
        let mut items = vec![
            ContextItem::new("base-instructions", "instruction", base_instructions, 100, 1.0, true),
            ContextItem::new("objective", "objective", prompt.clone(), 90, 1.0, true),
        ];
        items.extend(crate::services::context::base_context_items(&workspace, &prompt, 85));
        let agent_skill_ids = agent.as_ref().map(|r| r.skills.all()).unwrap_or_default();
        let mut skill_ids: Vec<String> = if !selected_skills.is_empty() {
            selected_skills.iter().take(8).cloned().collect()
        } else if !agent_skill_ids.is_empty() {
            agent_skill_ids.iter().take(4).cloned().collect()
        } else {
            Vec::new()
        };
        if skill_ids.is_empty() {
            skill_ids = skills::default_chat_skill_ids(&registry);
        }
        for skill_id in &skill_ids {
            if let Some(skill) = registry.get(skill_id) {
                if !used_skills.iter().any(|s| s == &skill.id) {
                    used_skills.push(skill.id.clone());
                    items.push(ContextItem::new(&skill.id, "skill", format!("{}\n{}", skill.description, skill.content), 70, 0.9, false));
                }
            }
        }
        let knowledge = forge.knowledge();
        let mut applied_memory: Option<(Vec<String>, Vec<String>)> = None;
        let memory_opts = MemoryBriefOptions {
            query: &prompt,
            agent: agent_id_value.as_deref(),
            skills: &skill_ids,
        };
        if let Ok((fragment, experience_ids, knowledge_ids)) =
            knowledge.context_fragment_with_refs_for(Some(project_id.as_str()), 6, &memory_opts)
        {
            if !fragment.trim().is_empty() {
                items.push(ContextItem::new("project-knowledge", "knowledge", fragment, 72, 0.8, false));
                applied_memory = Some((experience_ids, knowledge_ids));
            }
        }
        let budget = forge.evolution().context_budget(8000);
        let system_prompt = match assemble_context(items, budget) {
            Ok(artifact) => {
                // Only count memory as applied when the budget actually kept it.
                if artifact.manifest.iter().any(|(_, id, _)| id == "project-knowledge") {
                    if let Some((experience_ids, knowledge_ids)) = &applied_memory {
                        if let Err(err) = knowledge.record_applied_memory(
                            &run_id,
                            Some(&project_id),
                            experience_ids,
                            knowledge_ids,
                        ) {
                            eprintln!("[evolve] failed to record applied memory: {err}");
                        }
                    }
                }
                forge.record_context_manifest(
                    &run_id,
                    Some(&project_id),
                    "chat",
                    budget,
                    artifact.used_tokens,
                    &artifact.manifest,
                    &artifact.dropped,
                );
                artifact.text
            }
            Err(_) => "You are Forge's coding agent.".into(),
        };
        let mut tools = match &agent {
            Some(rev) => {
                let available = session_tool_names(context_mode);
                let refs: Vec<&str> = available.iter().map(String::as_str).collect();
                forge_application::resolve_agent_tools(rev, &refs).tools
            }
            None => session_tool_names(context_mode),
        };
        if context_mode && agent.is_some() {
            let allow_exec = tools.iter().any(|name| name == "run_command");
            forge_tools::extend_context_tools(&mut tools, allow_exec);
        }
        let session_dir = data_dir.join("sessions").join(&session_id);
        let spec = crate::services::agent_session::SessionSpec {
            session_id: session_id.clone(),
            workspace_id: "workspace-local".into(),
            cwd: workspace.to_string_lossy().into_owned(),
            system_prompt,
            model: model.as_ref().map(|(provider, id)| forge_protocol::runtime::ModelRef { provider: provider.clone(), id: id.clone() }),
            thinking_level: Some(thinking_level.clone()),
            skills: vec![],
            tools,
            persistence: Some(SessionPersistence {
                mode: "persistent".into(),
                directory: Some(session_dir.to_string_lossy().into_owned()),
                restore,
            }),
        };
        let model_label = model.as_ref().map(|(provider, id)| format!("{provider}/{id}")).unwrap_or_default();
        update_live(&run_id, |l| {
            l.model = model_label.clone();
            l.status = if model_label.is_empty() { "正在调用模型".into() } else { format!("正在调用模型 {model_label}") };
        });
        if let Err(err) = recovery.checkpoint(
            &run_id,
            Some(generation),
            "session_created",
            None,
            Some(&session_id),
            None,
            &json!({"restore": restore, "source": "desktop"}),
        ) {
            eprintln!("[forge] checkpoint failed: {err}");
        }

        let loop_state: std::sync::Mutex<(RunStatus, Option<String>)> =
            std::sync::Mutex::new((RunStatus::Completed, None));
        let last_heartbeat = std::sync::Mutex::new(std::time::Instant::now());
        let run_result = crate::services::agent_session::run_prompt_session(
            &data_dir,
            spec,
            &invocation_id,
            &model_prompt,
            images,
            Duration::from_secs(24 * 3600),
            |method, params, _state| {
                use crate::services::agent_session::LoopControl;
                match method {
                    "agent.textDelta" => {
                        let text = event_field(params, "text").to_string();
                        update_live(&run_id, |l| l.push_text(&text));
                    }
                    "agent.thinkingDelta" => {
                        let text = event_field(params, "text").to_string();
                        update_live(&run_id, |l| l.push_thinking(&text));
                    }
                    "agent.toolStarted" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let args = params.get("arguments").cloned().unwrap_or(Value::Null);
                        let arg = summarize_args(&name, &args);
                        update_live(&run_id, |l| {
                            l.push_tool(LiveTool {
                                id: id.clone(),
                                name: name.clone(),
                                arg,
                                state: "running".into(),
                                duration_ms: 0,
                                started_at_ms: now_ms(),
                            });
                            l.status = format!("正在执行工具 {name}");
                        });
                        if let Err(err) = recovery.checkpoint(
                            &run_id,
                            Some(generation),
                            "tool_started",
                            None,
                            Some(&session_id),
                            None,
                            &json!({"tool": name, "tool_call_id": id}),
                        ) {
                            eprintln!("[forge] checkpoint failed: {err}");
                        }
                    }
                    "agent.toolFinished" => {
                        let id = event_field(params, "toolCallId").to_string();
                        let name = event_field(params, "name").to_string();
                        let ok = !params.get("isError").and_then(|v| v.as_bool()).unwrap_or(false);
                        let now = now_ms();
                        update_live(&run_id, |l| {
                            let idx = l
                                .tools
                                .iter()
                                .rposition(|t| t.state == "running" && (t.id == id || t.name == name))
                                .or_else(|| l.tools.iter().rposition(|t| t.state == "running"));
                            if let Some(idx) = idx {
                                let started = l.tools[idx].started_at_ms;
                                l.tools[idx].state = if ok { "done" } else { "failed" }.into();
                                l.tools[idx].duration_ms = (now - started).max(0) as u64;
                            }
                            l.status = "模型正在处理…".into();
                        });
                        if let Err(err) = recovery.checkpoint(
                            &run_id,
                            Some(generation),
                            "tool_finished",
                            None,
                            Some(&session_id),
                            None,
                            &json!({"tool": name, "tool_call_id": id, "is_error": !ok}),
                        ) {
                            eprintln!("[forge] checkpoint failed: {err}");
                        }
                    }
                    "agent.retryStart" => {
                        let attempt = read_u64(params, "attempt");
                        let max_attempts = read_u64(params, "maxAttempts").max(attempt);
                        let delay_ms = read_u64(params, "delayMs");
                        update_live(&run_id, |l| {
                            l.status = format!(
                                "模型请求失败，{:.1}s 后重试（{attempt}/{max_attempts}）…",
                                delay_ms as f64 / 1000.0
                            );
                        });
                    }
                    "agent.retryEnd" => {
                        let ok = params.get("success").and_then(|v| v.as_bool()).unwrap_or(false);
                        update_live(&run_id, |l| {
                            if ok {
                                l.status = "模型重试成功，继续处理…".into();
                            }
                        });
                    }
                    "agent.compactionStart" => {
                        let reason = event_field(params, "reason").to_string();
                        update_live(&run_id, |l| {
                            l.status = "正在压缩上下文…".into();
                            l.push_compaction(LiveCompaction {
                                reason,
                                tokens_before: 0,
                                summary: String::new(),
                                aborted: false,
                                error_message: None,
                                done: false,
                            });
                        });
                    }
                    "agent.compactionEnd" => {
                        let reason = event_field(params, "reason").to_string();
                        let aborted = params.get("aborted").and_then(|v| v.as_bool()).unwrap_or(false);
                        let error = params
                            .get("errorMessage")
                            .and_then(|v| v.as_str())
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);
                        let result = params.get("result").filter(|v| v.is_object());
                        let tokens_before = result.and_then(|r| r.get("tokensBefore")).and_then(|v| v.as_u64()).unwrap_or(0);
                        let summary = result
                            .and_then(|r| r.get("summary"))
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        let context_usage = params.get("contextUsage").filter(|v| v.is_object()).cloned();
                        update_live(&run_id, |l| {
                            if let Some(cu) = context_usage {
                                l.context_usage = Some(cu);
                            }
                            l.finish_compaction(&reason, tokens_before, summary, aborted, error);
                            l.status = "上下文已压缩".into();
                        });
                    }
                    "agent.usage" => {
                        update_live(&run_id, |l| {
                            accumulate_usage(&mut l.usage, params);
                            if let Some(cu) = params.get("contextUsage").filter(|v| v.is_object()) {
                                l.context_usage = Some(cu.clone());
                            }
                        });
                        record_usage_span(&forge.storage, &run_id, None, params);
                    }
                    "agent.completed" => {
                        if let Err(err) = recovery.checkpoint(
                            &run_id,
                            Some(generation),
                            "agent_completed",
                            None,
                            Some(&session_id),
                            None,
                            &json!({"source": "desktop"}),
                        ) {
                            eprintln!("[forge] checkpoint failed: {err}");
                        }
                        return LoopControl::Break;
                    }
                    "agent.aborted" => {
                        if let Ok(mut state) = loop_state.lock() {
                            state.0 = RunStatus::Cancelled;
                        }
                        return LoopControl::Break;
                    }
                    "agent.failed" => {
                        if let Ok(mut state) = loop_state.lock() {
                            state.0 = RunStatus::Failed;
                            state.1 = Some(event_field(params, "error").to_string());
                        }
                        return LoopControl::Break;
                    }
                    _ => {}
                }
                LoopControl::Continue
            },
            |_state| {
                use crate::services::agent_session::LoopControl;
                if is_cancelled(&run_id) {
                    if let Ok(mut state) = loop_state.lock() {
                        state.0 = RunStatus::Cancelled;
                    }
                    return Some(LoopControl::Fail("__cancelled__".into()));
                }
                let mut hb = last_heartbeat.lock().unwrap();
                if hb.elapsed() >= Duration::from_secs(5) {
                    if let Err(err) = recovery.renew_lease(&run_id, &owner, generation, 30_000) {
                        eprintln!("[forge] lease renewal failed for run {run_id}: {err}");
                    }
                    *hb = std::time::Instant::now();
                }
                None
            },
        )
        .await;
        let (mut outcome, mut error_msg) = loop_state
            .into_inner()
            .unwrap_or((RunStatus::Failed, Some("loop state poisoned".into())));
        match run_result {
            Ok(_) => {}
            Err(err) if err == "__cancelled__" => {
                outcome = RunStatus::Cancelled;
            }
            Err(err) => {
                error_msg = Some(err);
                outcome = RunStatus::Failed;
            }
        }
        if let Some(err) = &error_msg {
            update_live(&run_id, |l| l.error = Some(err.clone()));
        }
        Ok(outcome)
    }
    .await;

    tool_router().unregister(&session_id);
    release_approvals_for_run(&run_id);
    release_questions_for_run(&run_id);
    release_plans_for_run(&run_id);
    if let Ok(mut set) = cancel_set().lock() {
        set.remove(&run_id);
    }

    let status_label = match &result {
        Ok(RunStatus::Completed) => "已完成".to_string(),
        Ok(RunStatus::Cancelled) => "已取消".to_string(),
        Ok(other) => other.as_str().to_string(),
        Err(err) => format!("失败: {err}"),
    };
    let (snapshot_text, snapshot_segments, snapshot_usage, snapshot_model, snapshot_context_usage, snapshot_error) = live_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&run_id).cloned())
        .map(|l| {
            let segments = l.segments_json();
            (l.text, segments, l.usage, l.model, l.context_usage, l.error.or_else(|| result.as_ref().err().cloned()))
        })
        .unwrap_or_else(|| {
            (
                String::new(),
                Vec::new(),
                TokenUsage::default(),
                String::new(),
                None,
                result.as_ref().err().cloned(),
            )
        });
    let duration_ms = live_map()
        .lock()
        .ok()
        .and_then(|map| map.get(&run_id).map(|l| (now_ms() - l.started_at).max(0)))
        .unwrap_or(0);

    update_live(&run_id, |l| {
        l.running = false;
        l.status = status_label.clone();
        l.finished_at = Some(now_ms());
        l.pending_approval = None;
        l.pending_question = None;
        l.pending_plan = None;
        if let Err(err) = &result {
            l.error = Some(err.clone());
            l.text.push_str(&format!("\n错误: {err}"));
        }
    });

    if let Ok(forge) = forge_for(&data_dir) {
        let payload = json!({
            "text": snapshot_text,
            "segments": snapshot_segments,
            "sessionId": session_id,
            "threadId": thread_id,
            "model": snapshot_model,
            "usage": snapshot_usage.json(),
            "contextUsage": snapshot_context_usage,
            "durationMs": duration_ms,
            "error": snapshot_error,
            "attachments": attachment_meta,
            "approvalPolicy": approval_policy,
            "thinkingLevel": thinking_level,
            "skills": used_skills,
            "selectedSkills": selected_skills_payload,
            "agentId": agent_id_value,
            "modelRef": requested_model.map(|(provider, id)| json!({"provider": provider, "id": id})),
        });
        let _ = forge.storage.append_event(NewEvent {
            project_id: Some(project_id.clone()),
            run_id: Some(run_id.clone()),
            task_id: None,
            attempt_id: None,
            event_type: "agent.transcript".into(),
            payload_json: payload.to_string(),
        });
        if let Ok(Some(mut run)) = forge.storage.get_run(&run_id) {
            let final_status = match &result {
                Ok(status) => *status,
                Err(_) => RunStatus::Failed,
            };
            let _ = forge.runs.transition(&mut run, final_status);
            if let Err(err) = forge.recovery().finish(
                &run_id,
                Some(generation),
                final_status.as_str(),
                final_status.as_str(),
                &json!({"source": "desktop"}),
            ) {
                eprintln!("[forge] failed to record resume completion: {err}");
            }
        }
        let _ = forge.knowledge().complete_evolution(&run_id);
        if let Err(err) = forge.observe_run(&run_id) {
            eprintln!("[forge] observation collection unavailable for {run_id}: {err}");
        }
    }
    lease_guard.release();
}

/// Shared projection of a persisted tool call row for `/events` and `/tool/retry`.
pub(crate) fn tool_call_json(call: &forge_store::ToolCallRecord) -> Value {
    let args: Value = serde_json::from_str(&call.arguments_json).unwrap_or(Value::Null);
    let result: Value = serde_json::from_str(&call.result_json).unwrap_or(Value::Null);
    let output = result
        .get("content")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|x| x.get("text"))
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string();
    let diff = result
        .get("metadata")
        .and_then(|m| m.get("diff"))
        .and_then(|d| d.as_str())
        .unwrap_or("")
        .to_string();
    let meta_path = result
        .get("metadata")
        .and_then(|m| m.get("path"))
        .and_then(|p| p.as_str())
        .map(str::to_string);
    let arg_path = args.get("path").and_then(|p| p.as_str()).map(str::to_string);
    let path = meta_path.or(arg_path);
    let error = result
        .get("error")
        .and_then(|e| e.get("message"))
        .and_then(|m| m.as_str())
        .unwrap_or("")
        .to_string();
    let diff_truncated = diff.chars().count() > 4000 || call.result_json.ends_with("…(truncated)");
    json!({
        "id": call.id,
        "toolCallId": call.tool_call_id,
        "name": call.name,
        "argSummary": summarize_args(&call.name, &args),
        "args": args,
        "success": call.success,
        "durationMs": call.duration_ms,
        "createdAt": call.created_at,
        "output": truncate_chars(&output, 1500),
        "diff": truncate_chars(&diff, 4000),
        "diffTruncated": diff_truncated,
        "path": path,
        "error": error,
    })
}

pub(crate) fn events_json(forge: &Forge, run_id: &str) -> Result<String, String> {
    let events = forge.runs.events(run_id, 0, 500).map_err(|e| e.to_string())?;
    let report = build_run_report(&forge.storage, run_id).ok();
    let calls = forge.storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let run = forge.storage.get_run(run_id).map_err(|e| e.to_string())?;
    let verification_raw = forge.storage.list_verification_results(run_id).map_err(|e| e.to_string())?;
    let plan_raw = forge.storage.latest_plan_revision(run_id).ok().flatten();

    let mut transcript = String::new();
    let mut transcript_error: Option<String> = None;
    let mut usage: Option<Value> = None;
    let mut model = String::new();
    let mut model_ref: Option<Value> = None;
    let mut thinking_level: Option<String> = None;
    let mut agent_id: Option<String> = None;
    let mut thread_id: Option<String> = None;
    let mut attachments: Vec<Value> = Vec::new();
    let mut skills: Vec<String> = Vec::new();
    let mut selected_skills: Vec<String> = Vec::new();
    let mut segments: Vec<Value> = Vec::new();
    let mut context_usage: Option<Value> = None;
    for event in &events {
        if event.event_type == "agent.transcript" {
            if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                if let Some(t) = v.get("text").and_then(|x| x.as_str()) {
                    transcript = t.to_string();
                }
                if let Some(arr) = v.get("segments").and_then(|x| x.as_array()) {
                    segments = arr.clone();
                }
                if let Some(tid) = transcript_thread_id(&v) {
                    thread_id = Some(tid);
                }
                if let Some(u) = v.get("usage") {
                    usage = Some(u.clone());
                }
                if let Some(m) = v.get("model").and_then(|x| x.as_str()) {
                    model = m.to_string();
                }
                if let Some(mr) = v.get("modelRef").filter(|x| x.is_object()) {
                    model_ref = Some(mr.clone());
                }
                if let Some(t) = v.get("thinkingLevel").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    thinking_level = Some(t.to_string());
                }
                if let Some(a) = v.get("agentId").and_then(|x| x.as_str()).filter(|s| !s.is_empty()) {
                    agent_id = Some(a.to_string());
                }
                if let Some(arr) = v.get("attachments").and_then(|x| x.as_array()) {
                    attachments = arr.clone();
                }
                if let Some(arr) = v.get("skills").and_then(|x| x.as_array()) {
                    skills = arr.iter().filter_map(|s| s.as_str()).map(str::to_string).collect();
                }
                if let Some(arr) = v.get("selectedSkills").and_then(|x| x.as_array()) {
                    selected_skills = arr.iter().filter_map(|s| s.as_str()).map(str::to_string).collect();
                }
                if let Some(cu) = v.get("contextUsage").filter(|x| x.is_object()) {
                    context_usage = Some(cu.clone());
                }
                transcript_error = v.get("error").and_then(|x| x.as_str()).filter(|s| !s.is_empty()).map(str::to_string);
            }
        } else if event.event_type == "thread.compacted" {
            if let Ok(v) = serde_json::from_str::<Value>(&event.payload_json) {
                if let Some(segment) = v.get("segment") {
                    segments.push(segment.clone());
                }
                if let Some(cu) = v.get("contextUsage").filter(|x| x.is_object()) {
                    context_usage = Some(cu.clone());
                }
            }
        }
    }

    let mut files: Vec<Value> = Vec::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut tool_calls: Vec<Value> = Vec::new();
    for call in &calls {
        let item = tool_call_json(call);
        if call.success && matches!(call.name.as_str(), "write_file" | "edit_file") {
            if let Some(path) = item.get("path").and_then(|p| p.as_str()) {
                if seen_files.insert(path.to_string()) {
                    files.push(json!({"path": path, "tool": call.name}));
                }
            }
        }
        tool_calls.push(item);
    }

    let verification: Vec<Value> = verification_raw
        .iter()
        .map(|(outcome, level, result_json)| {
            let parsed: Value = serde_json::from_str(result_json).unwrap_or(Value::Null);
            json!({"outcome": outcome, "level": level, "result": parsed})
        })
        .collect();

    let plan = plan_raw.map(|(rev, json_text)| {
        let parsed: Value = serde_json::from_str(&json_text).unwrap_or(Value::Null);
        json!({"revision": rev, "plan": parsed})
    });

    let run_json = match run {
        Some(r) => json!({
            "id": r.id, "projectId": r.project_id, "request": r.request,
            "status": r.status.as_str(), "strategy": r.strategy.as_str(),
            "createdAt": r.created_at, "updatedAt": r.updated_at,
            "transcript": transcript,
            "transcriptError": transcript_error,
            "usage": usage,
            "model": model,
            "threadId": thread_id.clone(),
        }),
        None => Value::Null,
    };
    let policy_thread = forge
        .storage
        .get_run_thread_id(run_id)
        .ok()
        .flatten()
        .or_else(|| thread_id.clone())
        .unwrap_or_else(|| run_id.to_string());
    let approval_policy = load_thread_policy(&forge.data_dir, &policy_thread);
    let default_thinking = load_ui_settings(&forge.data_dir)
        .thinking_level
        .filter(|v| valid_thinking_level(v))
        .unwrap_or_else(|| "medium".into());
    let event_list: Vec<Value> = events
        .iter()
        .map(|e| json!({"seq": e.seq, "type": e.event_type, "createdAt": e.created_at}))
        .collect();
    Ok(json!({
        "run": run_json,
        "events": event_list,
        "report": report,
        "toolCalls": tool_calls,
        "files": files,
        "verification": verification,
        "plan": plan,
        "attachments": attachments,
        "transcript": transcript,
        "segments": segments,
        "threadId": thread_id,
        "usage": usage,
        "contextUsage": context_usage,
        "model": model,
        "modelRef": model_ref,
        "skills": skills,
        "selectedSkills": selected_skills,
        "thinkingLevel": thinking_level.unwrap_or(default_thinking),
        "approvalPolicy": approval_policy,
        "agentId": agent_id,
    })
    .to_string())
}

pub(crate) fn verify(data_dir: &Path, params: &Value) -> Result<String, String> {
    let workspace = params.get("workspace").and_then(|v| v.as_str()).ok_or("missing workspace")?.to_string();
    let level_raw = params.get("level").and_then(|v| v.as_str()).unwrap_or("L2");
    let level = VerificationLevel::parse(level_raw).ok_or(format!("invalid level: {level_raw}"))?;
    let run_id = params.get("run_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let forge = forge_for(data_dir)?;
    let root = PathBuf::from(&workspace);
    let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
    let mut changed: Vec<String> = Vec::new();
    if !run_id.is_empty() {
        if let Ok(calls) = forge.storage.list_tool_calls(&run_id) {
            for call in calls {
                if call.success && matches!(call.name.as_str(), "write_file" | "edit_file") {
                    if let Ok(v) = serde_json::from_str::<Value>(&call.arguments_json) {
                        if let Some(p) = v.get("path").and_then(|p| p.as_str()) {
                            if !changed.iter().any(|c| c == p) {
                                changed.push(p.to_string());
                            }
                        }
                    }
                }
            }
        }
    }
    let plan = forge.verification.plan(&root, level, &changed).map_err(|e| e.to_string())?;
    let forge_c = forge.clone();
    let root_c = root.clone();
    let pid = project.id.to_string();
    let rid = run_id.clone();
    let level_label = plan.level.as_str().to_string();
    let (tx, rx) = std::sync::mpsc::channel::<Result<Value, String>>();
    tokio_rt().spawn(async move {
        let outcome = forge_c.verification.execute(&root_c, &plan, Some(&pid), Some(&rid)).await;
        let msg = match outcome {
            Ok(result) => serde_json::to_value(&result).map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.send(msg);
    });
    let result = rx.recv().map_err(|e| e.to_string())??;
    Ok(json!({"ok": true, "level": level_label, "result": result}).to_string())
}
