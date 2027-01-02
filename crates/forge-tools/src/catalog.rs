use crate::helpers::collect_files;
use crate::PluginTools;
use std::path::Path;

/// Canonical BLAKE3 hex hash matching `read_file`/`edit_file`/`write_file` `expected_hash`.
pub fn content_hash(text: &str) -> String {
    crate::helpers::hash_text(text)
}

/// Tool names exposed to a Pi session, including tools contributed by enabled plugins.


pub fn session_tool_names(plugins: &PluginTools) -> Vec<String> {
    let mut names: Vec<String> = TOOL_NAMES.iter().map(|s| s.to_string()).collect();
    for name in plugins.advertised_tools(true) {
        if !names.iter().any(|existing| existing == &name) {
            names.push(name);
        }
    }
    names
}

/// Lean role-scoped toolset for Mission / Team coding workers.
/// Omits planner/chat/unconfigured tools (`submit_plan`, `ask_user`, `screenshot`,
/// `web_search`, unused `mcp_*`, unwired `team_*`, and overlapping read variants).
pub fn worker_tool_names(has_mcp: bool, has_memory: bool) -> Vec<String> {
    let mut names: Vec<String> = vec![
        "read_file",
        "read_files",
        "edit_file",
        "write_file",
        "search_code",
        "list_files",
        "run_command",
        "get_file_outline",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    if has_memory {
        names.push("memory_search".into());
        names.push("memory_get".into());
    }
    if has_mcp {
        names.push("mcp_list_tools".into());
        names.push("mcp_call".into());
        names.push("mcp_list_resources".into());
        names.push("mcp_read_resource".into());
    }
    names
}

/// Lean read-only toolset for Mission planner and review gates.
pub fn readonly_mission_tool_names() -> Vec<String> {
    vec![
        "read_file",
        "read_files",
        "search_code",
        "list_files",
        "get_file_outline",
        "read_symbols",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

/// Read-only mission toolset including enabled plugin tools (e.g. Code Graph).
pub fn readonly_mission_tool_names_with_plugins(plugins: &PluginTools) -> Vec<String> {
    let mut names = readonly_mission_tool_names();
    plugins.extend_tools(&mut names, false);
    names
}

/// Workspace-relative text files under `root`, sorted, skipping the same
/// directories and extensions the `list_files` tool skips. The desktop project
/// tree reuses this so it shows what the agent can see. `root` is canonicalized
/// so symlinked temp paths on macOS still strip cleanly.
pub fn workspace_files(root: &Path, limit: usize) -> Vec<String> {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut files = Vec::new();
    collect_files(&root, &root, &mut files);
    files.sort();
    files.truncate(limit);
    files
}

pub const TOOL_NAMES: &[&str] = &[
    "read_file",
    "inspect_file",
    "read_files",
    "read_ranges",
    "query_json",
    "get_file_outline",
    "read_symbols",
    "get_public_api",
    "read_reference",
    "replace_symbol_body",
    "list_files",
    "search_code",
    "write_file",
    "edit_file",
    "run_command",
    "get_project_info",
    "submit_plan",
    "submit_result",
    "ask_user",
    "mcp_list_tools",
    "mcp_call",
    "mcp_list_resources",
    "mcp_read_resource",
    "web_search",
    "screenshot",
    "memory_search",
    "memory_get",
    "team_publish",
    "team_inbox",
];

pub(crate) const MAX_READ_BYTES: u64 = 1_000_000;
pub(crate) const DEFAULT_READ_LINES: usize = 500;
pub(crate) const MAX_READ_CHARS: usize = 16_000;
pub(crate) const MAX_LIST_ENTRIES: usize = 500;
pub(crate) const MAX_SEARCH_MATCHES: usize = 100;
pub(crate) const MAX_SCAN_FILES: usize = 5000;
pub(crate) const SKIP_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    ".forge",
    ".build",
    ".swiftpm",
    "DerivedData",
    "__pycache__",
    ".venv",
    "venv",
    ".pytest_cache",
    ".mypy_cache",
    ".gradle",
    ".dart_tool",
    ".next",
    ".nuxt",
    "Pods",
    ".cache",
    ".nsh",
    ".codegraph",
];
pub(crate) const SKIP_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "gif", "webp", "bmp", "ico", "tiff", "tif", "heic", "mp3", "wav", "ogg",
    "flac", "mp4", "mov", "avi", "mkv", "webm", "pdf", "zip", "tar", "gz", "bz2", "xz", "7z",
    "rar", "jar", "bin", "dat", "class", "o", "a", "dylib", "so", "dll", "exe", "ttf", "otf",
    "woff", "woff2", "eot", "sqlite", "db",
];

pub fn is_skipped_file(name: &str) -> bool {
    if name == ".DS_Store" || name.starts_with("._") {
        return true;
    }
    name.rsplit_once('.')
        .map(|(_, ext)| {
            SKIP_EXTENSIONS
                .iter()
                .any(|skip| ext.eq_ignore_ascii_case(skip))
        })
        .unwrap_or(false)
}

fn has_output_redirect(script: &str) -> bool {
    let bytes = script.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        if b != b'>' {
            continue;
        }
        let prev = if i > 0 { bytes[i - 1] } else { 0 };
        let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        if next != b'&' && !matches!(prev, b'-' | b'=' | b'>') {
            return true;
        }
    }
    false
}

fn looks_like_file_write(code: &str) -> bool {
    const WRITE_MARKERS: &[&str] = &[
        ".write(",
        "write_text(",
        "write_bytes(",
        "writefile(",
        "writefilesync(",
        "write_file(",
        "fs.write",
        "os.remove(",
        "os.unlink(",
        "os.rename(",
        "os.replace(",
        "shutil.",
        "fileutils.",
    ];
    if WRITE_MARKERS.iter().any(|marker| code.contains(marker)) {
        return true;
    }
    let opens_file = code.contains("open(") || code.contains(".open(");
    let write_mode = [
        "'w'", "\"w\"", "'wb'", "\"wb\"", "'a'", "\"a\"", "'x'", "\"x\"",
    ]
    .iter()
    .any(|mode| code.contains(mode));
    opens_file && write_mode
}

fn shell_write_verb(code: &str) -> bool {
    const VERBS: &[&str] = &[
        "touch ",
        "cp ",
        "mv ",
        "rm ",
        "ln ",
        "truncate ",
        "install ",
        "dd ",
        "mkdir ",
    ];
    code.split(|c| matches!(c, ';' | '&' | '|' | '\n'))
        .map(str::trim)
        .filter(|seg| !seg.is_empty())
        .any(|seg| VERBS.iter().any(|verb| seg.starts_with(verb)))
}

/// Deterministic guard for the observed bypass: scoped team workers editing source
/// through inline shell/interpreter commands instead of edit_file/write_file.
/// Script-file invocations (build/test scripts) stay allowed.
pub(crate) fn shell_edit_reason(program: &str, args: &[String]) -> Option<&'static str> {
    let exe = program
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(program)
        .to_ascii_lowercase();
    let exe = exe.trim_end_matches(".exe").trim_end_matches(".cmd");
    let inline = args.iter().any(|a| {
        if matches!(a.as_str(), "-c" | "-e" | "--eval" | "-p" | "--print") {
            return true;
        }
        if !a.starts_with('-') || a.starts_with("--") || a.len() < 2 {
            return false;
        }
        // Combined short flags such as `bash -lc`, `sh -ec`, `python -uc`, `node -pe`.
        let flags = &a[1..];
        flags.contains('c') || flags.contains('e') || flags.contains('p')
    });
    let in_place = args.iter().any(|a| {
        a == "-i" || a.starts_with("-i") || a == "--in-place" || a.starts_with("--in-place=")
    });
    if matches!(exe, "sed" | "gsed" | "perl" | "ruby") && in_place {
        return Some("in-place editing");
    }
    if exe == "tee" {
        return Some("tee file writing");
    }
    if !inline {
        return None;
    }
    let code = args.join(" ").to_ascii_lowercase();
    let script = args
        .iter()
        .filter(|a| !a.starts_with('-'))
        .cloned()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase();
    if matches!(
        exe,
        "sh" | "bash" | "zsh" | "dash" | "ksh" | "fish" | "cmd" | "powershell" | "pwsh"
    ) {
        if has_output_redirect(&script)
            || looks_like_file_write(&script)
            || shell_write_verb(&script)
        {
            return Some("shell file writing");
        }
        return None;
    }
    if exe.starts_with("python") || matches!(exe, "node" | "nodejs" | "ruby" | "perl" | "php") {
        if looks_like_file_write(&code) {
            return Some("interpreter file writing");
        }
    } else if matches!(exe, "awk" | "gawk" | "nawk")
        && code.contains("print")
        && has_output_redirect(&code)
    {
        return Some("awk file writing");
    }
    None
}
