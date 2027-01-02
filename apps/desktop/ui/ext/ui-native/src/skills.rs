//! Skills management: built-in resources plus `<data_dir>/skills` overlay,
//! with routes to list, save and delete user skills.

use crate::truncate_chars;
use crate::host_runtime::resources_dir;
use serde_json::{Value, json};
use std::path::Path;
use forge_context::{Skill, SkillRegistry};

fn safe_skill_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    if id.is_empty()
        || id.len() > 64
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || id == "."
        || id == ".."
    {
        return Err("技能 id 只能包含字母、数字、-、_，长度 1-64".into());
    }
    Ok(id.to_string())
}

fn single_line(raw: &str, max: usize) -> String {
    let line = raw.replace(['\r', '\n'], " ").trim().to_string();
    truncate_chars(&line, max)
}

fn toml_string(text: &str) -> String {
    let mut out = String::from("\"");
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn clean_list(value: Option<&Value>, pattern: fn(&str) -> bool) -> Vec<String> {
    let Some(list) = value.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for item in list {
        if let Some(text) = item.as_str().map(str::trim).filter(|s| !s.is_empty()) {
            if pattern(text) && !out.iter().any(|x| x == text) {
                out.push(text.to_string());
            }
        }
    }
    out
}

fn valid_phase(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && text.len() <= 40
}

fn valid_tool(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && text.len() <= 64
}

/// Effective registry: built-ins merged with the data-dir overlay.
pub(crate) fn load_registry(data_dir: &Path) -> Result<SkillRegistry, String> {
    load_registry_for_project(data_dir, None)
}

/// Effective registry for a project: built-ins, then global data-dir overlay,
/// then project overlay (`<data_dir>/project_skills/<project_id>`).
pub(crate) fn load_registry_for_project(
    data_dir: &Path,
    project_id: Option<&str>,
) -> Result<SkillRegistry, String> {
    let mut registry = SkillRegistry::load_dir(&resources_dir().join("skills"))?;
    let overlay = SkillRegistry::load_dir(&data_dir.join("skills"))?;
    registry.merge_overlay(overlay);
    if let Some(pid) = project_id.map(str::trim).filter(|s| {
        !s.is_empty()
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    }) {
        let project_overlay = SkillRegistry::load_dir(&data_dir.join("project_skills").join(pid))?;
        registry.merge_overlay(project_overlay);
    }
    Ok(registry)
}

/// Default chat skills: align on the request first, then engineering practice.
pub(crate) fn default_chat_skill_ids(registry: &SkillRegistry) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    // Two passes: explicit phase matches first (chat, then implement), wildcards
    // (`phases = []`) only fill remaining slots — never displace built-in defaults.
    for wildcard in [false, true] {
        for phase in ["chat", "implement"] {
            for skill in registry.select_for_phase(phase) {
                if skill.phases.is_empty() != wildcard {
                    continue;
                }
                if !ids.iter().any(|id| id == &skill.id) {
                    ids.push(skill.id.clone());
                }
                if ids.len() >= 2 {
                    return ids;
                }
            }
        }
    }
    ids
}

fn overlay_ids(data_dir: &Path) -> std::collections::HashSet<String> {
    SkillRegistry::load_dir(&data_dir.join("skills"))
        .map(|reg| reg.skills.into_iter().map(|s| s.id).collect())
        .unwrap_or_default()
}

fn builtin_ids() -> std::collections::HashSet<String> {
    SkillRegistry::load_dir(&resources_dir().join("skills"))
        .map(|reg| reg.skills.into_iter().map(|s| s.id).collect())
        .unwrap_or_default()
}

fn skill_json(skill: &Skill, builtin: bool, overlaid: bool) -> Value {
    json!({
        "id": skill.id,
        "version": skill.version,
        "description": skill.description,
        "content": skill.content,
        "phases": skill.phases,
        "requiresTools": skill.requires_tools,
        "maxContextTokens": skill.max_context_tokens,
        "manual": skill.manual,
        "builtin": builtin,
        "source": if overlaid { "overlay" } else { "builtin" },
    })
}

/// `/skills` → effective skills with builtin/overlay source flags.
pub(crate) fn list_route(data_dir: &Path) -> Result<String, String> {
    let registry = load_registry(data_dir)?;
    let builtins = builtin_ids();
    let overlays = overlay_ids(data_dir);
    let skills: Vec<Value> = registry
        .skills
        .iter()
        .map(|s| skill_json(s, builtins.contains(&s.id), overlays.contains(&s.id)))
        .collect();
    Ok(json!({"skills": skills}).to_string())
}

/// `/skills/save { id, description, content, phases?, requiresTools?, maxContextTokens?, manual? }`
/// Omitted fields keep the current effective skill's values (so editing content never
/// silently wipes phases/tools/budget or downgrades version); explicit `[]` clears lists.
pub(crate) fn save_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = safe_skill_id(
        params
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or("missing id")?,
    )?;
    let description = single_line(
        params
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or(""),
        300,
    );
    let content = params
        .get("content")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or("content is empty")?
        .to_string();
    if content.chars().count() > 50_000 {
        return Err("技能内容不能超过 50000 个字符".into());
    }
    let existing = load_registry(data_dir)
        .ok()
        .and_then(|reg| reg.get(&id).cloned());
    let phases = match params.get("phases").filter(|v| v.is_array()) {
        Some(_) => clean_list(params.get("phases"), valid_phase),
        None => existing
            .as_ref()
            .map(|s| s.phases.clone())
            .unwrap_or_default(),
    };
    let requires_tools = match params.get("requiresTools").filter(|v| v.is_array()) {
        Some(_) => clean_list(params.get("requiresTools"), valid_tool),
        None => existing
            .as_ref()
            .map(|s| s.requires_tools.clone())
            .unwrap_or_default(),
    };
    let max_tokens = params
        .get("maxContextTokens")
        .and_then(|v| v.as_u64())
        .map(|n| n.clamp(100, 8000) as usize)
        .or_else(|| existing.as_ref().map(|s| s.max_context_tokens))
        .unwrap_or(1500);
    let manual = params
        .get("manual")
        .and_then(|v| v.as_bool())
        .or_else(|| existing.as_ref().map(|s| s.manual))
        .unwrap_or(false);
    let version = existing
        .as_ref()
        .map(|s| s.version.clone())
        .unwrap_or_else(|| "1.0.0".to_string());

    let dir = data_dir.join("skills").join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建技能目录: {e}"))?;
    let frontmatter = format!(
        "---\nname: {}\ndescription: {}\n---\n{}\n",
        id,
        single_line(&description, 300),
        content
    );
    std::fs::write(dir.join("SKILL.md"), frontmatter).map_err(|e| e.to_string())?;
    let manifest = format!(
        "id = {}\nversion = {}\ncategory = \"\"\nphases = [{}]\nrequires_tools = [{}]\nmax_context_tokens = {}\nmanual = {}\n",
        toml_string(&id),
        toml_string(&version),
        phases.iter().map(|p| toml_string(p)).collect::<Vec<_>>().join(", "),
        requires_tools.iter().map(|t| toml_string(t)).collect::<Vec<_>>().join(", "),
        max_tokens,
        manual,
    );
    std::fs::write(dir.join("manifest.toml"), manifest).map_err(|e| e.to_string())?;

    let registry = load_registry(data_dir)?;
    let skill = registry.get(&id).ok_or("保存后未能读取技能")?;
    Ok(json!({
        "ok": true,
        "skill": skill_json(skill, builtin_ids().contains(&id), true),
    })
    .to_string())
}

/// `/skills/delete { id }` → remove the data-dir overlay (restoring any builtin).
pub(crate) fn delete_route(data_dir: &Path, params: &Value) -> Result<String, String> {
    let id = safe_skill_id(
        params
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or("missing id")?,
    )?;
    let dir = data_dir.join("skills").join(&id);
    if !dir.exists() {
        return Err("没有可删除的自定义技能（内置技能不可删除）".into());
    }
    std::fs::remove_dir_all(&dir).map_err(|e| e.to_string())?;
    let restored = builtin_ids().contains(&id);
    Ok(json!({"ok": true, "id": id, "restoredBuiltin": restored}).to_string())
}

#[cfg(test)]
#[path = "skills_tests.rs"]
mod tests;
