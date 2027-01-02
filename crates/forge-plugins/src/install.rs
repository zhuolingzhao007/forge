//! Installing and removing user plugin directories.

use std::fs;
use std::path::Path;

use crate::manifest::{builtin_manifests, parse_manifest};
use crate::registry::{user_plugins_dir, PluginRegistry, PluginSource, TOGGLE_LOCK};

/// Install a local plugin directory into `<data_dir>/plugins/<id>`.
pub fn install_plugin_from_dir(
    data_dir: &Path,
    source_dir: &Path,
) -> Result<PluginRegistry, String> {
    let _guard = TOGGLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let manifest_path = source_dir.join("plugin.toml");
    let text = fs::read_to_string(&manifest_path).map_err(|err| {
        format!(
            "failed to read plugin manifest {}: {err}",
            manifest_path.display()
        )
    })?;
    let manifest = parse_manifest(&text)?;
    let id = manifest.id.clone();
    if builtin_manifests().iter().any(|builtin| builtin.id == id) {
        return Err(format!(
            "plugin id `{id}` conflicts with a builtin plugin"
        ));
    }
    if !source_dir.is_dir() {
        return Err(format!(
            "plugin source is not a directory: {}",
            source_dir.display()
        ));
    }

    let plugins_dir = user_plugins_dir(data_dir);
    fs::create_dir_all(&plugins_dir)
        .map_err(|err| format!("failed to create {}: {err}", plugins_dir.display()))?;
    let suffix = unique_suffix();
    let staging = plugins_dir.join(format!(".install-{id}-{suffix}"));
    let target = plugins_dir.join(&id);

    let copy_result = copy_tree_rejecting_symlinks(source_dir, &staging);
    if let Err(err) = copy_result {
        let _ = remove_path(&staging);
        return Err(err);
    }
    if let Err(err) = remove_path(&target) {
        let _ = remove_path(&staging);
        return Err(err);
    }
    if let Err(err) = fs::rename(&staging, &target) {
        let _ = remove_path(&staging);
        return Err(format!(
            "failed to move installed plugin into {}: {err}",
            target.display()
        ));
    }
    Ok(PluginRegistry::load(data_dir))
}

/// Remove an installed user plugin directory and its state.
pub fn remove_plugin(data_dir: &Path, id: &str) -> Result<PluginRegistry, String> {
    let _guard = TOGGLE_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut registry = PluginRegistry::load(data_dir);
    let entry = registry
        .get(id)
        .ok_or_else(|| format!("unknown plugin: {id}"))?;
    if entry.source != PluginSource::User {
        return Err(format!("cannot remove builtin plugin `{id}`"));
    }
    let plugins_dir = user_plugins_dir(data_dir);
    let dir = registry
        .plugin_dir(id)
        .ok_or_else(|| format!("plugin `{id}` has no user directory"))?;
    if dir == plugins_dir || !dir.starts_with(&plugins_dir) {
        return Err(format!(
            "refusing to remove plugin directory outside user plugins dir: {}",
            dir.display()
        ));
    }
    if let Ok(meta) = fs::symlink_metadata(&dir) {
        if meta.file_type().is_symlink() {
            return Err(format!(
                "refusing to remove symlinked plugin directory {}",
                dir.display()
            ));
        }
        if meta.is_dir() {
            fs::remove_dir_all(&dir)
                .map_err(|err| format!("failed to remove {}: {err}", dir.display()))?;
        } else {
            return Err(format!(
                "plugin path is not a directory: {}",
                dir.display()
            ));
        }
    }
    registry.entries.retain(|entry| entry.manifest.id != id);
    registry.enabled.remove(id);
    registry.config.remove(id);
    registry.save()?;
    Ok(PluginRegistry::load(data_dir))
}

fn unique_suffix() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{nanos}", std::process::id())
}

fn copy_tree_rejecting_symlinks(source: &Path, target: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(source)
        .map_err(|err| format!("failed to inspect {}: {err}", source.display()))?;
    if meta.file_type().is_symlink() {
        return Err(format!(
            "refusing to copy symlinked plugin path {}",
            source.display()
        ));
    }
    if !meta.is_dir() {
        return Err(format!(
            "plugin path is not a directory: {}",
            source.display()
        ));
    }
    fs::create_dir_all(target)
        .map_err(|err| format!("failed to create {}: {err}", target.display()))?;
    let entries = fs::read_dir(source)
        .map_err(|err| format!("failed to read {}: {err}", source.display()))?;
    for entry in entries {
        let entry = entry.map_err(|err| format!("failed to read {}: {err}", source.display()))?;
        let path = entry.path();
        let dest = target.join(entry.file_name());
        let meta = fs::symlink_metadata(&path)
            .map_err(|err| format!("failed to inspect {}: {err}", path.display()))?;
        if meta.file_type().is_symlink() {
            return Err(format!("refusing to copy symlink {}", path.display()));
        }
        if meta.is_dir() {
            copy_tree_rejecting_symlinks(&path, &dest)?;
        } else if meta.is_file() {
            fs::copy(&path, &dest)
                .map_err(|err| format!("failed to copy {}: {err}", path.display()))?;
        } else {
            return Err(format!(
                "unsupported plugin entry type at {}",
                path.display()
            ));
        }
    }
    Ok(())
}

fn remove_path(path: &Path) -> Result<(), String> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(format!("failed to inspect {}: {err}", path.display())),
    };
    if meta.file_type().is_symlink() || meta.is_file() {
        fs::remove_file(path)
            .map_err(|err| format!("failed to remove {}: {err}", path.display()))
    } else {
        fs::remove_dir_all(path)
            .map_err(|err| format!("failed to remove {}: {err}", path.display()))
    }
}
