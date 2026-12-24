//! File-layout helpers for Evolution releases: overlaid skills and approved
//! configuration artifacts. Every revision is retained so rollback is a copy.

use forge_domain::ForgeError;
use serde_json::Value;
use std::path::{Path, PathBuf};

fn safe_id(raw: &str) -> Result<&str, ForgeError> {
    let raw = raw.trim();
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ForgeError::InvalidInput(format!(
            "invalid release id: {raw}"
        )));
    }
    Ok(raw)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), ForgeError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", uuid::Uuid::new_v4()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn copy_tree(src: &Path, dst: &Path) -> Result<(), ForgeError> {
    if !src.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file() {
            std::fs::copy(&path, dst.join(entry.file_name()))?;
        }
    }
    Ok(())
}

fn skill_history_dir(data_dir: &Path, skill_id: &str) -> PathBuf {
    data_dir.join("evolution/skill_history").join(skill_id)
}

pub fn skill_overlay_dir(data_dir: &Path, skill_id: &str) -> Result<PathBuf, ForgeError> {
    Ok(data_dir.join("skills").join(safe_id(skill_id)?))
}

fn scoped_history_dir(data_dir: &Path, skill_id: &str, project_id: Option<&str>) -> PathBuf {
    match project_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(pid) => data_dir
            .join("evolution/skill_history_projects")
            .join(pid)
            .join(skill_id),
        None => skill_history_dir(data_dir, skill_id),
    }
}

fn scoped_overlay_dir(
    data_dir: &Path,
    skill_id: &str,
    project_id: Option<&str>,
) -> Result<PathBuf, ForgeError> {
    match project_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(pid) => project_skill_overlay_dir(data_dir, pid, skill_id),
        None => skill_overlay_dir(data_dir, skill_id),
    }
}

/// Project-level skill overlay directory (`<data_dir>/project_skills/<pid>/<skill>`),
/// kept outside `<data_dir>/skills` so global overlay scans never pick it up.
pub fn project_skill_overlay_dir(
    data_dir: &Path,
    project_id: &str,
    skill_id: &str,
) -> Result<PathBuf, ForgeError> {
    Ok(data_dir
        .join("project_skills")
        .join(safe_id(project_id)?)
        .join(safe_id(skill_id)?))
}

pub fn next_skill_revision_for(
    data_dir: &Path,
    skill_id: &str,
    project_id: Option<&str>,
) -> Result<u64, ForgeError> {
    let id = safe_id(skill_id)?;
    let dir = scoped_history_dir(data_dir, id, project_id);
    let mut max = 0u64;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(num) = name.strip_prefix('r').and_then(|s| s.parse::<u64>().ok()) {
                max = max.max(num);
            }
        }
    }
    Ok(max + 1)
}

pub fn backup_active_skill_for(
    data_dir: &Path,
    skill_id: &str,
    project_id: Option<&str>,
    active_revision: u64,
) -> Result<(), ForgeError> {
    let id = safe_id(skill_id)?;
    let dst = scoped_history_dir(data_dir, id, project_id).join(format!("r{active_revision}"));
    if dst.is_dir() {
        return Ok(());
    }
    copy_tree(&scoped_overlay_dir(data_dir, id, project_id)?, &dst)
}

pub fn write_skill_revision_for(
    data_dir: &Path,
    skill_id: &str,
    project_id: Option<&str>,
    revision: u64,
    content: &str,
    manifest: Option<&str>,
) -> Result<(), ForgeError> {
    let id = safe_id(skill_id)?;
    let history = scoped_history_dir(data_dir, id, project_id).join(format!("r{revision}"));
    let manifest_text = manifest
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("id = \"{id}\"\nversion = \"1.0.0\"\n"));
    write_atomic(&history.join("SKILL.md"), content.as_bytes())?;
    write_atomic(&history.join("manifest.toml"), manifest_text.as_bytes())?;
    let active = scoped_overlay_dir(data_dir, id, project_id)?;
    std::fs::create_dir_all(&active)?;
    write_atomic(&active.join("SKILL.md"), content.as_bytes())?;
    write_atomic(&active.join("manifest.toml"), manifest_text.as_bytes())?;
    Ok(())
}

pub fn restore_skill_revision_for(
    data_dir: &Path,
    skill_id: &str,
    project_id: Option<&str>,
    revision: Option<u64>,
) -> Result<(), ForgeError> {
    let id = safe_id(skill_id)?;
    let active = scoped_overlay_dir(data_dir, id, project_id)?;
    match revision {
        Some(rev) => {
            let history = scoped_history_dir(data_dir, id, project_id).join(format!("r{rev}"));
            if !history.is_dir() {
                return Err(ForgeError::InvalidInput(format!(
                    "skill revision r{rev} not found for {id}"
                )));
            }
            std::fs::create_dir_all(&active)?;
            for file in ["SKILL.md", "manifest.toml"] {
                let src = history.join(file);
                if src.is_file() {
                    std::fs::copy(&src, active.join(file))?;
                }
            }
        }
        None => {
            if active.is_dir() {
                std::fs::remove_dir_all(&active)?;
            }
        }
    }
    Ok(())
}

pub fn next_skill_revision(data_dir: &Path, skill_id: &str) -> Result<u64, ForgeError> {
    let id = safe_id(skill_id)?;
    let dir = skill_history_dir(data_dir, id);
    let mut max = 0u64;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(num) = name.strip_prefix('r').and_then(|s| s.parse::<u64>().ok()) {
                max = max.max(num);
            }
        }
    }
    Ok(max + 1)
}

#[cfg(test)]
pub fn backup_active_skill(
    data_dir: &Path,
    skill_id: &str,
    active_revision: u64,
) -> Result<(), ForgeError> {
    let id = safe_id(skill_id)?;
    let dst = skill_history_dir(data_dir, id).join(format!("r{active_revision}"));
    if dst.is_dir() {
        return Ok(());
    }
    copy_tree(&skill_overlay_dir(data_dir, id)?, &dst)
}

#[cfg(test)]
pub fn write_skill_revision(
    data_dir: &Path,
    skill_id: &str,
    revision: u64,
    content: &str,
    manifest: Option<&str>,
) -> Result<(), ForgeError> {
    let id = safe_id(skill_id)?;
    let history = skill_history_dir(data_dir, id).join(format!("r{revision}"));
    let manifest_text = manifest
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("id = \"{id}\"\nversion = \"1.0.0\"\n"));
    write_atomic(&history.join("SKILL.md"), content.as_bytes())?;
    write_atomic(&history.join("manifest.toml"), manifest_text.as_bytes())?;
    let active = skill_overlay_dir(data_dir, id)?;
    std::fs::create_dir_all(&active)?;
    write_atomic(&active.join("SKILL.md"), content.as_bytes())?;
    write_atomic(&active.join("manifest.toml"), manifest_text.as_bytes())?;
    Ok(())
}

/// Restore the overlay for `revision`, or remove the overlay when `None`
/// (builtin baseline).
#[cfg(test)]
pub fn restore_skill_revision(
    data_dir: &Path,
    skill_id: &str,
    revision: Option<u64>,
) -> Result<(), ForgeError> {
    let id = safe_id(skill_id)?;
    let active = skill_overlay_dir(data_dir, id)?;
    match revision {
        Some(rev) => {
            let history = skill_history_dir(data_dir, id).join(format!("r{rev}"));
            if !history.is_dir() {
                return Err(ForgeError::InvalidInput(format!(
                    "skill revision r{rev} not found for {id}"
                )));
            }
            std::fs::create_dir_all(&active)?;
            for file in ["SKILL.md", "manifest.toml"] {
                let src = history.join(file);
                if src.is_file() {
                    std::fs::copy(&src, active.join(file))?;
                }
            }
        }
        None => {
            if active.is_dir() {
                std::fs::remove_dir_all(&active)?;
            }
        }
    }
    Ok(())
}

fn config_dir(data_dir: &Path, target_kind: &str, target_id: &str) -> Result<PathBuf, ForgeError> {
    Ok(data_dir
        .join("evolution/configs")
        .join(safe_id(target_kind)?)
        .join(safe_id(target_id)?))
}

pub fn next_config_revision(
    data_dir: &Path,
    target_kind: &str,
    target_id: &str,
) -> Result<u64, ForgeError> {
    let dir = config_dir(data_dir, target_kind, target_id)?;
    let mut max = 0u64;
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if let Some(num) = name
                .strip_prefix('r')
                .and_then(|s| s.strip_suffix(".json"))
                .and_then(|s| s.parse::<u64>().ok())
            {
                max = max.max(num);
            }
        }
    }
    Ok(max + 1)
}

pub fn write_config_revision(
    data_dir: &Path,
    target_kind: &str,
    target_id: &str,
    revision: u64,
    config: &Value,
) -> Result<(), ForgeError> {
    let dir = config_dir(data_dir, target_kind, target_id)?;
    let bytes = serde_json::to_vec_pretty(config)?;
    write_atomic(&dir.join(format!("r{revision}.json")), &bytes)
}

pub fn read_config_revision(
    data_dir: &Path,
    target_kind: &str,
    target_id: &str,
    revision: u64,
) -> Result<Option<Value>, ForgeError> {
    if revision == 0 {
        return Ok(None);
    }
    let path = config_dir(data_dir, target_kind, target_id)?.join(format!("r{revision}.json"));
    if !path.is_file() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_slice(&std::fs::read(path)?)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skill_revisions_backup_restore_and_baseline_removal() {
        let dir = std::env::temp_dir().join(format!("forge-evo-release-{}", uuid::Uuid::new_v4()));
        write_skill_revision(&dir, "review-changes", 1, "v1", None).unwrap();
        assert_eq!(
            std::fs::read_to_string(
                skill_overlay_dir(&dir, "review-changes")
                    .unwrap()
                    .join("SKILL.md")
            )
            .unwrap(),
            "v1"
        );
        backup_active_skill(&dir, "review-changes", 1).unwrap();
        write_skill_revision(
            &dir,
            "review-changes",
            2,
            "v2",
            Some("id = \"review-changes\"\n"),
        )
        .unwrap();
        assert_eq!(next_skill_revision(&dir, "review-changes").unwrap(), 3);
        restore_skill_revision(&dir, "review-changes", Some(1)).unwrap();
        assert_eq!(
            std::fs::read_to_string(
                skill_overlay_dir(&dir, "review-changes")
                    .unwrap()
                    .join("SKILL.md")
            )
            .unwrap(),
            "v1"
        );
        restore_skill_revision(&dir, "review-changes", None).unwrap();
        assert!(!skill_overlay_dir(&dir, "review-changes").unwrap().exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_revisions_are_immutable_files() {
        let dir = std::env::temp_dir().join(format!("forge-evo-config-{}", uuid::Uuid::new_v4()));
        let config = serde_json::json!({"max_items": 4});
        write_config_revision(&dir, "context_policy", "global", 1, &config).unwrap();
        assert_eq!(
            next_config_revision(&dir, "context_policy", "global").unwrap(),
            2
        );
        assert_eq!(
            read_config_revision(&dir, "context_policy", "global", 1)
                .unwrap()
                .unwrap()["max_items"],
            4
        );
        assert!(read_config_revision(&dir, "context_policy", "global", 0)
            .unwrap()
            .is_none());
        assert!(write_config_revision(&dir, "../bad", "x", 1, &config).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
