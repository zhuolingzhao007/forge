use super::*;
use crate::lab::BuildSpec;
use std::path::{Path, PathBuf};

pub const CODE_PATCH_KIND: &str = "code_patch";

pub const CODE_PATCH_TARGET_ID: &str = "forge";

pub(crate) const MAX_PATCH_FILES: usize = 24;

pub(crate) const MAX_FILE_BYTES: usize = 400_000;

pub(crate) const MAX_TOTAL_BYTES: usize = 1_200_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodePatchFile {
    pub path: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_blake3: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CodePatchSpec {
    #[serde(default)]
    pub summary: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge_repo: Option<String>,
    pub files: Vec<CodePatchFile>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FileDiffSummary {
    pub path: String,
    pub is_new: bool,
    pub added_lines: usize,
    pub removed_lines: usize,
    pub before_blake3: Option<String>,
    pub after_blake3: String,
    pub diff: String,
    pub security_sensitive: bool,
}

/// Strict relative-path validation: only Forge source trees, no traversal, no
/// migrations, .git, target, credentials or Cargo dependency manifests.
pub fn validate_patch_path(path: &str) -> Result<String, ForgeError> {
    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.len() > 240 {
        return Err(ForgeError::InvalidInput("补丁路径为空或超长".into()));
    }
    if trimmed.starts_with('/')
        || trimmed.contains('\\')
        || trimmed.contains('~')
        || trimmed.contains(':')
        || trimmed.contains('\0')
    {
        return Err(ForgeError::InvalidInput(format!(
            "补丁路径不是安全的相对路径：{trimmed}"
        )));
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    for part in &parts {
        if part.is_empty() || *part == "." || *part == ".." {
            return Err(ForgeError::InvalidInput(format!(
                "补丁路径包含非法路径段：{trimmed}"
            )));
        }
        if part.starts_with('.') {
            return Err(ForgeError::InvalidInput(format!(
                "禁止修改隐藏文件/目录（如 .git、.env）：{trimmed}"
            )));
        }
    }
    let forbidden = [
        "migrations",
        "target",
        "node_modules",
        "dist",
        "dist",
        ".nsh",
    ];
    for f in forbidden {
        if parts.iter().any(|p| *p == f) {
            return Err(ForgeError::InvalidInput(format!(
                "禁止修改目录 {f}（迁移/构建产物不可自举篡改）：{trimmed}"
            )));
        }
    }
    let allowed_prefixes = [
        "crates/",
        "apps/desktop/ui/src/",
        "apps/desktop/ui/ext/ui-native/src/",
        "runtime/pi/src/",
    ];
    if !allowed_prefixes.iter().any(|p| trimmed.starts_with(p)) {
        return Err(ForgeError::InvalidInput(format!(
            "路径不在允许修改的 Forge 源码目录内（仅允许 crates/、runtime/pi/src/、apps/desktop/ui/src/ 与 ext/ui-native/src/）：{trimmed}"
        )));
    }
    let ext = Path::new(trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let allowed_ext = match trimmed.starts_with("runtime/pi/src/")
        || trimmed.starts_with("apps/desktop/ui/src/")
    {
        true => matches!(ext, "ts" | "tsx" | "js" | "json"),
        false => matches!(ext, "rs"),
    };
    if !allowed_ext {
        return Err(ForgeError::InvalidInput(format!(
            "仅允许修改源代码文件（.rs/.ts/.tsx），不允许改 Cargo.toml/锁文件/脚本：{trimmed}"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn is_security_sensitive_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    [
        "guard",
        "approval",
        "sandbox",
        "auth",
        "secret",
        "token",
        "policy",
        "mcp.rs",
        "forge-tools/src/lib.rs",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

pub fn parse_code_patch(change: &Value) -> Result<CodePatchSpec, ForgeError> {
    let raw = change.get("code_patch").ok_or_else(|| {
        ForgeError::InvalidInput("提案缺少 proposed_change.code_patch 代码补丁载荷".into())
    })?;
    let spec: CodePatchSpec = serde_json::from_value(raw.clone())
        .map_err(|e| ForgeError::InvalidInput(format!("code_patch 格式错误: {e}")))?;
    validate_code_patch_spec(&spec)?;
    Ok(spec)
}

pub fn validate_code_patch_spec(spec: &CodePatchSpec) -> Result<(), ForgeError> {
    if spec.files.is_empty() || spec.files.len() > MAX_PATCH_FILES {
        return Err(ForgeError::InvalidInput(format!(
            "code_patch.files 数量需在 1..={MAX_PATCH_FILES} 之间"
        )));
    }
    let mut total = 0usize;
    let mut seen = std::collections::BTreeSet::new();
    for f in &spec.files {
        let clean = validate_patch_path(&f.path)?;
        if !seen.insert(clean.clone()) {
            return Err(ForgeError::InvalidInput(format!("重复的补丁路径：{clean}")));
        }
        if f.content.trim().is_empty() || f.content.len() > MAX_FILE_BYTES {
            return Err(ForgeError::InvalidInput(format!(
                "文件 {} 内容为空或超过 {}KB 上限",
                f.path,
                MAX_FILE_BYTES / 1024
            )));
        }
        total += f.content.len();
    }
    if total > MAX_TOTAL_BYTES {
        return Err(ForgeError::InvalidInput("补丁总大小超过 1.2MB 上限".into()));
    }
    Ok(())
}

/// Locate the Forge source checkout root (has workspace Cargo.toml and crates/).
pub fn find_forge_repo_root(
    data_dir: &Path,
    override_path: Option<&str>,
) -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(p) = override_path.map(str::trim).filter(|s| !s.is_empty()) {
        candidates.push(PathBuf::from(p));
    }
    if let Ok(env_root) = std::env::var("FORGE_SELF_REPO") {
        if !env_root.trim().is_empty() {
            candidates.push(PathBuf::from(env_root));
        }
    }
    // Compile-time workspace root of forge-application (<root>/crates/forge-application).
    if let Some(p) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
    {
        candidates.push(p.to_path_buf());
    }
    // Active projects in storage whose root is Forge itself.
    if let Ok(storage) = forge_store::Storage::open(data_dir.join("forge.db")) {
        if let Ok(projects) = storage.list_projects() {
            for proj in projects {
                let Ok(proj) = storage.project_for_workspace(proj.id.as_str()) else { continue };
                if Path::new(&proj.root)
                    .join("crates/forge-application")
                    .is_dir()
                {
                    candidates.push(PathBuf::from(&proj.root));
                }
            }
        }
    }
    for c in candidates {
        if let Ok(canon) = c.canonicalize() {
            if canon.join("Cargo.toml").is_file() && canon.join("crates/forge-application").is_dir()
            {
                return Ok(canon);
            }
        }
    }
    Err("找不到 Forge 源码仓库根目录（需包含 Cargo.toml 与 crates/forge-application）；请在参数中指定 forgeRepo 路径".into())
}

pub fn sandbox_code_build_spec() -> BuildSpec {
    BuildSpec { timeout_secs: 2400, ..Default::default() }
}

pub(crate) fn unified_diff(path: &str, before: &str, after: &str) -> (usize, usize, String) {
    let diff = TextDiff::from_lines(before, after);
    let mut added = 0usize;
    let mut removed = 0usize;
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => added += 1,
            similar::ChangeTag::Delete => removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    let mut out = format!("--- a/{path}\n+++ b/{path}\n");
    let unified = diff.unified_diff().context_radius(3).to_string();
    if unified.trim().is_empty() {
        out.push_str("(内容无变化)\n");
    } else {
        out.push_str(&unified);
    }
    (added, removed, out)
}
