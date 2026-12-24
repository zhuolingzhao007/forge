//! Settings administration routes: MCP server management/probing, Context Mode
//! index stats & purge, and local data/runtime diagnostics.

use super::*;
use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

fn non_empty_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn canonical_or_self(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

/// Resolves the config file for `scope`, refusing project `.mcp.json` writes to
/// paths that are not opened project roots.
fn mcp_target_file(data_dir: &Path, params: &Value) -> Result<PathBuf, String> {
    let scope = params
        .get("scope")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .unwrap_or("");
    match scope {
        "global" => Ok(data_dir.join("mcp.json")),
        "project" => {
            let ws = non_empty_str(params, "workspace").ok_or("project 作用域需要 workspace")?;
            let forge = forge_for(data_dir)?;
            let root = files::project_root(&forge, ws)?;
            Ok(root.join(".mcp.json"))
        }
        _ => Err(format!(
            "无效的 MCP scope: {scope}（须为 global 或 project）"
        )),
    }
}

fn default_project_root(data_dir: &Path, forge: &Forge) -> Option<PathBuf> {
    let projects = forge.projects.list().ok()?;
    if let Some(pid) = load_ui_settings(data_dir).project_id {
        if let Some(p) = projects.iter().find(|p| p.id.to_string() == pid) {
            return Some(PathBuf::from(&p.root));
        }
    }
    projects.first().map(|p| PathBuf::from(&p.root))
}

pub(crate) fn mcp_servers_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let root = match non_empty_str(params, "workspace") {
        Some(ws) => canonical_or_self(Path::new(ws)),
        None => default_project_root(data_dir, &forge)
            .map(|p| canonical_or_self(&p))
            .unwrap_or_else(|| data_dir.to_path_buf()),
    };
    let servers = forge_tools::list_servers_with_meta(&root, Some(data_dir))?;
    Ok(json!({"servers": servers}).to_string())
}

pub(crate) fn mcp_save_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let name = params
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or("missing name")?;
    let file = mcp_target_file(data_dir, params)?;
    forge_tools::upsert_mcp_server(&file, name, params)?;
    Ok(json!({"ok": true, "file": file.to_string_lossy()}).to_string())
}

pub(crate) fn mcp_delete_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let name = non_empty_str(params, "name").ok_or("missing name")?;
    let file = mcp_target_file(data_dir, params)?;
    let deleted = forge_tools::delete_mcp_server(&file, name)?;
    Ok(json!({"ok": true, "deleted": deleted}).to_string())
}

pub(crate) fn mcp_import_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let raw_config = params.get("config").ok_or("missing config")?;
    let parsed;
    let config = match raw_config {
        Value::String(text) => {
            parsed = serde_json::from_str::<Value>(text)
                .map_err(|e| format!("配置不是有效 JSON: {e}"))?;
            &parsed
        }
        other => other,
    };
    let overwrite = params
        .get("overwrite")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let file = mcp_target_file(data_dir, params)?;
    let result = forge_tools::import_mcp_servers(&file, config, overwrite)?;
    Ok(result.to_string())
}

pub(crate) fn mcp_toggle_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let name = non_empty_str(params, "name").ok_or("missing name")?;
    let enabled = params
        .get("enabled")
        .and_then(|v| v.as_bool())
        .ok_or("missing enabled")?;
    let file = mcp_target_file(data_dir, params)?;
    forge_tools::set_mcp_server_enabled(&file, name, enabled)?;
    Ok(json!({"ok": true}).to_string())
}

fn read_saved_server(file: &Path, name: &str) -> Option<Value> {
    let text = fs::read_to_string(file).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    value
        .get("mcpServers")?
        .get(name)
        .filter(|v| v.is_object())
        .cloned()
}

fn spec_parts(spec: &Value) -> Result<(String, Vec<String>, BTreeMap<String, String>), String> {
    let command = spec
        .get("command")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("MCP server command 不能为空")?
        .to_string();
    let args: Vec<String> = spec
        .get("args")
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let mut env = BTreeMap::new();
    if let Some(map) = spec.get("env").and_then(|v| v.as_object()) {
        for (k, v) in map {
            if let Some(s) = v.as_str() {
                env.insert(k.clone(), s.to_string());
            }
        }
    }
    Ok((command, args, env))
}

/// Locates a saved server across project then global files when scope is not pinned.
fn find_saved_server(
    data_dir: &Path,
    params: &Value,
    name: &str,
) -> Result<(Value, Option<PathBuf>), String> {
    if params
        .get("scope")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .is_some()
    {
        let file = mcp_target_file(data_dir, params)?;
        let spec = read_saved_server(&file, name)
            .ok_or_else(|| format!("MCP server {name} 不存在于 {}", file.display()))?;
        let parent = file.parent().map(Path::to_path_buf);
        return Ok((spec, parent));
    }
    if let Some(ws) = non_empty_str(params, "workspace") {
        let project_file = PathBuf::from(ws).join(".mcp.json");
        if let Some(spec) = read_saved_server(&project_file, name) {
            let parent = project_file.parent().map(Path::to_path_buf);
            return Ok((spec, parent));
        }
    }
    let global_file = data_dir.join("mcp.json");
    if let Some(spec) = read_saved_server(&global_file, name) {
        return Ok((spec, None));
    }
    Err(format!("未找到 MCP server {name} 的配置"))
}

fn probe_working_dir(data_dir: &Path, params: &Value, saved_parent: Option<PathBuf>) -> PathBuf {
    if let Some(ws) = non_empty_str(params, "workspace") {
        return canonical_or_self(Path::new(ws));
    }
    let scope_project = params.get("scope").and_then(|v| v.as_str()) == Some("project");
    if scope_project {
        if let Some(parent) = saved_parent {
            return canonical_or_self(&parent);
        }
    }
    if let Ok(forge) = forge_for(data_dir) {
        if let Some(root) = default_project_root(data_dir, &forge) {
            return canonical_or_self(&root);
        }
    }
    data_dir.to_path_buf()
}

pub(crate) fn mcp_test_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let has_command = non_empty_str(params, "command").is_some();
    let saved_name = non_empty_str(params, "name");
    let (command, args, env, saved_parent) = if !has_command {
        let name = saved_name.ok_or("缺少 MCP server name 或 command")?;
        let (spec, parent) = find_saved_server(data_dir, params, name)?;
        let (command, args, env) = spec_parts(&spec)?;
        (command, args, env, parent)
    } else {
        let command = non_empty_str(params, "command").unwrap_or("").to_string();
        let args: Vec<String> = params
            .get("args")
            .and_then(|v| v.as_array())
            .map(|list| {
                list.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let mut env = BTreeMap::new();
        if let Some(map) = params.get("env").and_then(|v| v.as_object()) {
            for (k, v) in map {
                if let Some(s) = v.as_str() {
                    env.insert(k.clone(), s.to_string());
                }
            }
        } else if let Some(env_name) = non_empty_str(params, "useSavedEnvFor")
            .or_else(|| non_empty_str(params, "preserveEnvFromName"))
        {
            if let Ok((spec, _)) = find_saved_server(data_dir, params, env_name) {
                if let Ok((_, _, saved_env)) = spec_parts(&spec) {
                    env = saved_env;
                }
            }
        }
        (command, args, env, None)
    };
    let root = probe_working_dir(data_dir, params, saved_parent);
    let result = forge_tools::probe_mcp_server(&command, &args, &env, &root)?;
    Ok(result.to_string())
}

pub(crate) fn context_index_stats_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    let projects = forge.projects.list().map_err(|e| e.to_string())?;
    let selected = params
        .get("projectId")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|pid| projects.iter().find(|p| p.id.to_string() == pid))
        .or_else(|| {
            let pid = load_ui_settings(data_dir).project_id?;
            projects.iter().find(move |p| p.id.to_string() == pid)
        })
        .or_else(|| projects.first());
    let Some(project) = selected else {
        return Ok(json!({
            "ok": true,
            "hasProject": false,
            "projectName": null,
            "root": null,
            "sourceCount": 0,
            "chunkCount": 0,
            "indexedBytes": 0,
            "returnedBytes": 0,
            "purgedSources": 0
        })
        .to_string());
    };
    let canonical_root =
        fs::canonicalize(&project.root).unwrap_or_else(|_| PathBuf::from(&project.root));
    let scope = canonical_root.to_string_lossy().into_owned();
    let mut purged_sources = 0usize;
    if params
        .get("purge")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
    {
        let (s, _c) = forge
            .storage
            .purge_context_sources(&scope, None, true)
            .map_err(|e| e.to_string())?;
        purged_sources = s;
    }
    let stats = forge
        .storage
        .context_stats(&scope)
        .map_err(|e| e.to_string())?;
    Ok(json!({
        "ok": true,
        "hasProject": true,
        "projectName": project.name,
        "root": project.root,
        "sourceCount": stats.source_count,
        "chunkCount": stats.chunk_count,
        "indexedBytes": stats.indexed_bytes,
        "returnedBytes": stats.returned_bytes,
        "purgedSources": purged_sources
    })
    .to_string())
}

/// Sums regular file sizes below `dir` without following symlinks, visiting at
/// most `max_entries` directory entries.
fn dir_size_capped(dir: &Path, max_entries: usize) -> u64 {
    let mut total = 0u64;
    let mut visited = 0usize;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(meta) = fs::symlink_metadata(&current) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries {
            let Ok(entry) = entry else { continue };
            visited += 1;
            if visited > max_entries {
                return total;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                continue;
            };
            if meta.is_dir() {
                stack.push(entry.path());
            } else if meta.is_file() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

fn find_node_binary() -> Option<PathBuf> {
    if let Some(path_env) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_env) {
            let candidate = dir.join("node");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let shim = home.join(".local/share/mise/shims/node");
        if shim.is_file() {
            return Some(shim);
        }
    }
    for fallback in [
        "/opt/homebrew/bin/node",
        "/usr/local/bin/node",
        "/usr/bin/node",
    ] {
        let p = PathBuf::from(fallback);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn node_status() -> (bool, String) {
    let bin = find_node_binary().unwrap_or_else(|| PathBuf::from("node"));
    match Command::new(&bin).arg("--version").output() {
        Ok(out) if out.status.success() => {
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if stdout.is_empty() {
                String::from_utf8_lossy(&out.stderr).trim().to_string()
            } else {
                stdout
            };
            (
                true,
                if detail.is_empty() {
                    bin.to_string_lossy().into_owned()
                } else {
                    detail
                },
            )
        }
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            (
                false,
                if stderr.is_empty() {
                    format!("node --version 退出码 {}", out.status)
                } else {
                    stderr
                },
            )
        }
        Err(e) => (false, format!("无法运行 node: {e}")),
    }
}

fn find_layerfs_bins() -> (Option<PathBuf>, Option<PathBuf>) {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut explicit_cli: Option<PathBuf> = None;
    if let Some(bin) = std::env::var_os("FORGE_LAYERFS_BIN").map(PathBuf::from) {
        if bin.is_dir() {
            dirs.push(bin);
        } else {
            if let Some(parent) = bin.parent() {
                dirs.push(parent.to_path_buf());
            }
            if bin.file_name().and_then(|s| s.to_str()) == Some("layerfs") && bin.is_file() {
                explicit_cli = Some(bin);
            }
        }
    }
    if let Some(path_env) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_env));
    }
    let find_in =
        |name: &str| -> Option<PathBuf> { dirs.iter().map(|d| d.join(name)).find(|p| p.is_file()) };
    (
        explicit_cli.or_else(|| find_in("layerfs")),
        find_in("layerfs-daemon"),
    )
}

pub(crate) fn system_info_route(data_dir: &Path, _params: &Value) -> Result<String, String> {
    let mut dir_sizes = serde_json::Map::new();
    for name in [
        "sessions",
        "attachments",
        "checkpoints",
        "objects",
        "exports",
    ] {
        dir_sizes.insert(
            name.to_string(),
            json!(dir_size_capped(&data_dir.join(name), 10_000)),
        );
    }
    let db_bytes: u64 = ["forge.db", "forge.db-wal", "forge.db-shm"]
        .iter()
        .map(|name| data_dir.join(name))
        .filter_map(|p| fs::symlink_metadata(p).ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum();

    let rt_dir = runtime_dir();
    let rt_entry = rt_dir.join("dist/main.js");
    let (node_ok, node_detail) = node_status();
    let (layerfs_cli, layerfs_daemon) = find_layerfs_bins();
    let layerfs_ok = layerfs_daemon.is_some();
    let show_path = |p: &Option<PathBuf>| {
        p.as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "未找到".to_string())
    };
    let layerfs_detail = format!(
        "layerfs: {} · layerfs-daemon: {}",
        show_path(&layerfs_cli),
        show_path(&layerfs_daemon)
    );

    let (models, providers) = load_models(data_dir);
    let model_error = model_config_error(data_dir);
    let configured_count = providers.iter().filter(|p| p.configured).count();

    Ok(json!({
        "dataDir": data_dir.to_string_lossy(),
        "piDir": forge_pi_dir(data_dir).to_string_lossy(),
        "uiSettingsPath": settings_path(data_dir).to_string_lossy(),
        "mcpGlobalPath": data_dir.join("mcp.json").to_string_lossy(),
        "dbBytes": db_bytes,
        "dirSizes": Value::Object(dir_sizes),
        "runtimeDir": rt_dir.to_string_lossy(),
        "piRuntimeOk": rt_entry.exists(),
        "piRuntimePath": rt_entry.to_string_lossy(),
        "nodeOk": node_ok,
        "nodeDetail": node_detail,
        "layerfsOk": layerfs_ok,
        "layerfsDetail": layerfs_detail,
        "modelCount": models.len(),
        "providerCount": providers.len(),
        "configuredProviderCount": configured_count,
        "modelConfigError": model_error,
    })
    .to_string())
}

#[cfg(test)]
#[path = "settings_admin_tests.rs"]
mod tests;
