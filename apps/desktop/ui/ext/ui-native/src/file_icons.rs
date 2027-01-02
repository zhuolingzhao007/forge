//! File icon resource pack: bundled Material Icon Theme JSON
//! (`resources/file-icons/material.json`), optionally overridden by
//! `<data_dir>/file-icons/material.json`.

use crate::host_runtime::resources_dir;
use serde_json::Value;
use std::path::Path;

const PACK_REL: &str = "file-icons/material.json";

pub(crate) fn route(data_dir: &Path) -> Result<String, String> {
    let override_path = data_dir.join(PACK_REL);
    let path = if override_path.is_file() {
        override_path
    } else {
        resources_dir().join(PACK_REL)
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("读取图标资源包失败: {e}"))?;
    let value: Value =
        serde_json::from_str(&text).map_err(|e| format!("图标资源包格式错误: {e}"))?;
    if !value.is_object() {
        return Err("图标资源包必须是 JSON 对象".into());
    }
    Ok(text)
}

#[cfg(test)]
#[path = "file_icons_tests.rs"]
mod file_icons_tests;
