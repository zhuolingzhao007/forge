//! Pure file-to-group mapping and per-node verification command matching.

use std::collections::{BTreeMap, BTreeSet};

use forge_protocol::graph::CodeMapNodeKind;
use forge_protocol::project::{ProjectCommand, ProjectModule};

use super::prompt_limits::MAX_NODE_COMMANDS;

#[derive(Clone)]
pub(super) struct GroupAccum {
    pub id: String,
    pub label: String,
    pub path: String,
    pub kind: CodeMapNodeKind,
    pub files: BTreeSet<String>,
}

fn norm_rel_path(path: &str) -> &str {
    let t = path.trim_matches('/');
    if t == "." {
        ""
    } else {
        t
    }
}

pub(super) fn non_root_module_dirs(modules: &[ProjectModule]) -> Vec<&ProjectModule> {
    let mut list: Vec<&ProjectModule> = modules
        .iter()
        .filter(|m| !m.path.is_empty() && m.path != ".")
        .collect();
    list.sort_by(|a, b| {
        b.path
            .len()
            .cmp(&a.path.len())
            .then_with(|| a.path.cmp(&b.path))
    });
    list
}

pub(super) fn root_label(
    modules: &[ProjectModule],
    package_names: &BTreeMap<String, String>,
) -> String {
    modules
        .iter()
        .find(|m| m.path == ".")
        .map(|m| m.name.clone())
        .or_else(|| package_names.get(".").cloned())
        .unwrap_or_else(|| ".".to_string())
}

pub(super) fn l1_group_for_file(
    file: &str,
    non_root_modules: &[&ProjectModule],
    root_label: &str,
) -> (String, String, CodeMapNodeKind, String) {
    if let Some(m) = non_root_modules
        .iter()
        .find(|m| file.starts_with(&format!("{}/", m.path)))
    {
        return (
            m.path.clone(),
            m.name.clone(),
            CodeMapNodeKind::Module,
            m.path.clone(),
        );
    }
    if let Some(slash) = file.find('/') {
        let seg = &file[..slash];
        return (
            seg.to_string(),
            seg.to_string(),
            CodeMapNodeKind::Group,
            seg.to_string(),
        );
    }
    (
        ".".to_string(),
        root_label.to_string(),
        CodeMapNodeKind::Module,
        ".".to_string(),
    )
}

pub(super) fn view_group_for_file(
    file: &str,
    scope: &str,
    non_root_modules: &[&ProjectModule],
    modules: &[ProjectModule],
    root_label: &str,
) -> Option<(String, String, CodeMapNodeKind, String)> {
    if scope.is_empty() {
        return Some(l1_group_for_file(file, non_root_modules, root_label));
    }
    let prefix = format!("{scope}/");
    let rest = file.strip_prefix(&prefix)?;
    if rest.is_empty() {
        return None;
    }
    if let Some(slash) = rest.find('/') {
        let seg = &rest[..slash];
        let id = format!("{scope}/{seg}");
        let label = modules
            .iter()
            .find(|m| m.path == id)
            .map(|m| m.name.clone())
            .unwrap_or_else(|| seg.to_string());
        Some((id.clone(), label, CodeMapNodeKind::Group, id))
    } else {
        Some((
            file.to_string(),
            rest.to_string(),
            CodeMapNodeKind::File,
            file.to_string(),
        ))
    }
}

pub(super) fn node_commands(
    group: &GroupAccum,
    all_commands: &[ProjectCommand],
) -> Vec<ProjectCommand> {
    if group.kind == CodeMapNodeKind::File || group.id == super::OTHER_NODE_ID {
        return Vec::new();
    }
    let node_dir = norm_rel_path(&group.path);
    fn cwd_norm(c: &ProjectCommand) -> &str {
        norm_rel_path(&c.cwd)
    }

    let mut picked: Vec<usize> = Vec::new();
    for (idx, cmd) in all_commands.iter().enumerate() {
        if picked.len() >= MAX_NODE_COMMANDS {
            break;
        }
        if cwd_norm(cmd) == node_dir {
            picked.push(idx);
        }
    }
    if !node_dir.is_empty() && picked.len() < MAX_NODE_COMMANDS {
        for (idx, cmd) in all_commands.iter().enumerate() {
            if picked.len() >= MAX_NODE_COMMANDS {
                break;
            }
            if picked.contains(&idx) {
                continue;
            }
            if cwd_norm(cmd).starts_with(&format!("{node_dir}/")) {
                picked.push(idx);
            }
        }
    }
    if !node_dir.is_empty() && picked.len() < MAX_NODE_COMMANDS {
        let has_rust = group.files.iter().any(|f| f.ends_with(".rs"));
        let has_ts = group.files.iter().any(|f| {
            f.ends_with(".ts") || f.ends_with(".tsx") || f.ends_with(".js") || f.ends_with(".jsx")
        });
        for (idx, cmd) in all_commands.iter().enumerate() {
            if picked.len() >= MAX_NODE_COMMANDS {
                break;
            }
            if picked.contains(&idx) || !cwd_norm(cmd).is_empty() {
                continue;
            }
            let fits = (has_rust && cmd.program == "cargo")
                || (has_ts && matches!(cmd.program.as_str(), "npm" | "pnpm" | "nsh" | "node"));
            if fits {
                picked.push(idx);
            }
        }
    }
    picked
        .into_iter()
        .map(|idx| all_commands[idx].clone())
        .collect()
}
