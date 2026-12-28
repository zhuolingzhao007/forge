pub mod index;
pub use index::*;
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DiscoveredCommand {
    pub id: String,
    pub capability: String,
    pub program: String,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectInventory {
    pub root: String,
    pub markers: Vec<String>,
    pub commands: Vec<DiscoveredCommand>,
    pub is_git: bool,
}

pub const MANIFESTS: &[&str] = &[
    "Cargo.toml", "package.json", "Package.swift", "pyproject.toml", "go.mod",
    "nsh.json", "pnpm-workspace.yaml", "pom.xml", "build.gradle", "build.gradle.kts", ".agent/project.toml",
];

/// Cheap project discovery: manifest markers + declared commands from .agent/project.toml.
pub fn discover(root: &Path) -> Result<ProjectInventory, String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let markers = MANIFESTS.iter()
        .filter(|m| root.join(m).is_file())
        .map(|m| m.to_string())
        .collect();
    #[derive(Deserialize)]
    struct RawCommand {
        #[serde(default)]
        id: String,
        capability: String,
        program: String,
        #[serde(default)]
        args: Vec<String>,
    }
    #[derive(Deserialize, Default)]
    struct RawConfig {
        #[serde(default)]
        commands: Vec<RawCommand>,
    }
    let commands = std::fs::read_to_string(root.join(".agent/project.toml"))
        .ok()
        .and_then(|s| toml::from_str::<RawConfig>(&s).ok())
        .map(|c| {
            c.commands
                .into_iter()
                .map(|r| DiscoveredCommand { id: r.id, capability: r.capability, program: r.program, args: r.args })
                .collect()
        })
        .unwrap_or_else(Vec::new);
    Ok(ProjectInventory { root: root.to_string_lossy().into_owned(), markers, commands, is_git: root.join(".git").exists() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discovers_markers_and_commands() {
        let dir = std::env::temp_dir().join(format!("forge-project-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join(".agent")).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname=\"x\"").unwrap();
        std::fs::write(dir.join(".agent/project.toml"), "[[commands]]\nid=\"t\"\ncapability=\"test\"\nprogram=\"cargo\"\nargs=[\"test\"]\n").unwrap();
        let inv = discover(&dir).unwrap();
        assert!(inv.markers.contains(&"Cargo.toml".to_string()));
        assert_eq!(inv.commands.len(), 1);
        assert_eq!(inv.commands[0].program, "cargo");
        let _ = std::fs::remove_dir_all(dir);
    }
}
