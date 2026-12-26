//! File icon resource pack: `<resources>/file-icons.json` plus SVG files in the
//! sibling `file-icons/` directory, optionally overridden by
//! `<data_dir>/file-icons.json` (and `<data_dir>/file-icons/`).

use super::*;

fn safe_icon_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn push_icon_name(out: &mut Vec<String>, name: Option<&str>) {
    let Some(name) = name.map(str::trim).filter(|n| safe_icon_name(n)) else {
        return;
    };
    if !out.iter().any(|n| n == name) {
        out.push(name.to_string());
    }
}

fn collect_icon_names(manifest: &Value) -> Vec<String> {
    let mut names = Vec::new();
    if let Some(folders) = manifest.get("folders").and_then(|v| v.as_object()) {
        for value in folders.values() {
            push_icon_name(&mut names, value.as_str());
        }
    }
    push_icon_name(&mut names, manifest.pointer("/default/icon").and_then(|v| v.as_str()));
    if let Some(groups) = manifest.get("groups").and_then(|v| v.as_array()) {
        for group in groups {
            push_icon_name(&mut names, group.get("icon").and_then(|v| v.as_str()));
        }
    }
    if let Some(filenames) = manifest.get("filenames").and_then(|v| v.as_object()) {
        for spec in filenames.values() {
            push_icon_name(&mut names, spec.get("icon").and_then(|v| v.as_str()));
        }
    }
    names
}

pub(crate) fn route(data_dir: &Path) -> Result<String, String> {
    let override_manifest = data_dir.join("file-icons.json");
    let (manifest_path, icons_dir) = if override_manifest.is_file() {
        let icons = data_dir.join("file-icons");
        let dir = if icons.is_dir() { icons } else { resources_dir().join("file-icons") };
        (override_manifest, dir)
    } else {
        (resources_dir().join("file-icons.json"), resources_dir().join("file-icons"))
    };
    let text = std::fs::read_to_string(&manifest_path).map_err(|e| format!("读取图标资源包失败: {e}"))?;
    let mut manifest: Value =
        serde_json::from_str(&text).map_err(|e| format!("图标资源包格式错误: {e}"))?;
    let mut icons = serde_json::Map::new();
    for name in collect_icon_names(&manifest) {
        let markup = std::fs::read_to_string(icons_dir.join(format!("{name}.svg")))
            .ok()
            .filter(|svg| svg.contains("<svg"))
            .unwrap_or_else(|| icon_markup("file"));
        icons.insert(name, Value::String(markup));
    }
    let obj = manifest.as_object_mut().ok_or("图标资源包必须是 JSON 对象")?;
    obj.insert("icons".into(), Value::Object(icons));
    serde_json::to_string(&manifest).map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "file_icons_tests.rs"]
mod file_icons_tests;
