use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TestTarget {
    pub id: String,
    pub component: Option<String>,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommandPlan {
    pub id: String,
    pub kind: String,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub timeout_seconds: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryResult {
    pub provider: String,
    pub markers: Vec<String>,
    pub test_targets: Vec<TestTarget>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ContextRequest {
    pub root: String,
    pub objective: String,
    pub phase: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvidedContextItem {
    pub id: String,
    pub kind: String,
    pub content: String,
    pub priority: u32,
    pub relevance: f32,
    pub required: bool,
}

pub trait DiscoveryProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn detect(&self, root: &Path) -> bool;
    fn discover(&self, root: &Path) -> DiscoveryResult;
}

pub trait VerificationProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn commands(&self, root: &Path, level: u8, changed: &[String]) -> Vec<CommandPlan>;
}

pub trait ContextProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn collect(&self, request: &ContextRequest) -> Vec<ProvidedContextItem>;
}

pub struct CargoProvider;
impl DiscoveryProvider for CargoProvider {
    fn id(&self) -> &'static str { "cargo" }
    fn detect(&self, root: &Path) -> bool { root.join("Cargo.toml").exists() }
    fn discover(&self, _root: &Path) -> DiscoveryResult {
        DiscoveryResult {
            provider: DiscoveryProvider::id(self).into(),
            markers: vec!["Cargo.toml".into()],
            test_targets: vec![TestTarget { id: "cargo-test".into(), component: None, program: "cargo".into(), args: vec!["test".into()], cwd: ".".into() }],
        }
    }
}
impl VerificationProvider for CargoProvider {
    fn id(&self) -> &'static str { "cargo" }
    fn commands(&self, root: &Path, level: u8, _changed: &[String]) -> Vec<CommandPlan> {
        if !root.join("Cargo.toml").exists() { return vec![]; }
        let mut out = vec![CommandPlan { id: "cargo-check".into(), kind: "type-check".into(), program: "cargo".into(), args: vec!["check".into()], cwd: ".".into(), timeout_seconds: 600 }];
        if level >= 2 {
            out.push(CommandPlan { id: "cargo-test".into(), kind: "test".into(), program: "cargo".into(), args: vec!["test".into()], cwd: ".".into(), timeout_seconds: 900 });
        }
        out
    }
}

pub struct NpmProvider;
impl DiscoveryProvider for NpmProvider {
    fn id(&self) -> &'static str { "npm" }
    fn detect(&self, root: &Path) -> bool { root.join("package.json").exists() }
    fn discover(&self, _root: &Path) -> DiscoveryResult {
        DiscoveryResult { provider: DiscoveryProvider::id(self).into(), markers: vec!["package.json".into()], test_targets: vec![TestTarget { id: "npm-test".into(), component: None, program: "npm".into(), args: vec!["run".into(), "test".into()], cwd: ".".into() }] }
    }
}
impl VerificationProvider for NpmProvider {
    fn id(&self) -> &'static str { "npm" }
    fn commands(&self, root: &Path, level: u8, _changed: &[String]) -> Vec<CommandPlan> {
        let Ok(text) = std::fs::read_to_string(root.join("package.json")) else { return vec![]; };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else { return vec![]; };
        let has = |name: &str| value.get("scripts").and_then(|s| s.get(name)).and_then(|v| v.as_str()).is_some();
        let mut out = Vec::new();
        if has("lint") {
            out.push(CommandPlan { id: "npm-lint".into(), kind: "lint".into(), program: "npm".into(), args: vec!["run".into(), "lint".into()], cwd: ".".into(), timeout_seconds: 600 });
        } else if has("typecheck") {
            out.push(CommandPlan { id: "npm-typecheck".into(), kind: "type-check".into(), program: "npm".into(), args: vec!["run".into(), "typecheck".into()], cwd: ".".into(), timeout_seconds: 600 });
        }
        if level >= 2 && has("test") {
            out.push(CommandPlan { id: "npm-test".into(), kind: "test".into(), program: "npm".into(), args: vec!["run".into(), "test".into()], cwd: ".".into(), timeout_seconds: 600 });
        }
        out
    }
}

pub struct SwiftProvider;
impl DiscoveryProvider for SwiftProvider {
    fn id(&self) -> &'static str { "swift" }
    fn detect(&self, root: &Path) -> bool { root.join("Package.swift").exists() }
    fn discover(&self, _root: &Path) -> DiscoveryResult {
        DiscoveryResult {
            provider: DiscoveryProvider::id(self).into(),
            markers: vec!["Package.swift".into()],
            test_targets: vec![TestTarget { id: "swift-test".into(), component: None, program: "swift".into(), args: vec!["test".into()], cwd: ".".into() }],
        }
    }
}
impl VerificationProvider for SwiftProvider {
    fn id(&self) -> &'static str { "swift" }
    fn commands(&self, root: &Path, level: u8, _changed: &[String]) -> Vec<CommandPlan> {
        if !root.join("Package.swift").exists() { return vec![]; }
        let mut out = vec![CommandPlan { id: "swift-build".into(), kind: "type-check".into(), program: "swift".into(), args: vec!["build".into()], cwd: ".".into(), timeout_seconds: 900 }];
        if level >= 2 {
            out.push(CommandPlan { id: "swift-test".into(), kind: "test".into(), program: "swift".into(), args: vec!["test".into()], cwd: ".".into(), timeout_seconds: 900 });
        }
        out
    }
}

pub struct ReadmeContextProvider;
impl ContextProvider for ReadmeContextProvider {
    fn id(&self) -> &'static str { "readme-context" }
    fn collect(&self, request: &ContextRequest) -> Vec<ProvidedContextItem> {
        let root = Path::new(&request.root);
        let mut out = Vec::new();
        for (file, id) in [("README.md", "project-readme"), (".agent/architecture.md", "architecture")] {
            if let Ok(text) = std::fs::read_to_string(root.join(file)) {
                if !text.trim().is_empty() {
                    let excerpt: String = text.chars().take(3000).collect();
                    out.push(ProvidedContextItem { id: id.into(), kind: "project-context".into(), content: excerpt, priority: 45, relevance: 0.6, required: false });
                }
            }
        }
        out
    }
}

pub struct ProviderRegistry {
    pub discovery: Vec<Box<dyn DiscoveryProvider>>,
    pub verification: Vec<Box<dyn VerificationProvider>>,
    pub context: Vec<Box<dyn ContextProvider>>,
    pub disabled: Vec<String>,
}

impl ProviderRegistry {
    pub fn builtin() -> Self {
        Self {
            discovery: vec![Box::new(CargoProvider), Box::new(NpmProvider), Box::new(SwiftProvider)],
            verification: vec![Box::new(CargoProvider), Box::new(NpmProvider), Box::new(SwiftProvider)],
            context: vec![Box::new(ReadmeContextProvider)],
            disabled: Vec::new(),
        }
    }
    pub fn load_for_project(root: &Path) -> Self {
        let mut reg = Self::builtin();
        #[derive(Deserialize, Default)]
        struct File { #[serde(default)] enabled: Vec<String>, #[serde(default)] disabled: Vec<String> }
        if let Ok(text) = std::fs::read_to_string(root.join(".agent/providers.toml")) {
            if let Ok(cfg) = toml::from_str::<File>(&text) {
                if !cfg.enabled.is_empty() {
                    reg.discovery.retain(|p| cfg.enabled.iter().any(|e| e == p.id()));
                    reg.verification.retain(|p| cfg.enabled.iter().any(|e| e == p.id()));
                }
                reg.disabled = cfg.disabled;
            }
        }
        reg
    }
    pub fn discover(&self, root: &Path) -> Vec<DiscoveryResult> {
        self.discovery.iter().filter(|p| p.detect(root) && !self.disabled.iter().any(|d| d == p.id())).map(|p| p.discover(root)).collect()
    }
    pub fn verification_commands(&self, root: &Path, level: u8, changed: &[String]) -> Vec<CommandPlan> {
        let mut out = Vec::new();
        for p in &self.verification {
            if self.disabled.iter().any(|d| d == p.id()) { continue; }
            // first matching provider wins to avoid duplicate build systems in polyglot repos
            let cmds = p.commands(root, level, changed);
            if !cmds.is_empty() { out = cmds; break; }
        }
        out
    }
    pub fn context_items(&self, request: &ContextRequest) -> Vec<ProvidedContextItem> {
        self.context.iter().flat_map(|p| p.collect(request)).collect()
    }
    pub fn list(&self) -> Vec<(&'static str, &'static str)> {
        let mut out = Vec::new();
        for p in &self.discovery { out.push(("discovery", p.id())); }
        for p in &self.verification { out.push(("verification", p.id())); }
        for p in &self.context { out.push(("context", p.id())); }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    #[test]
    fn cargo_provider_returns_check_and_test_commands() {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("forge-prov-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname=\"x\"").unwrap();
        std::fs::write(dir.join("README.md"), "# Demo").unwrap();
        let reg = ProviderRegistry::load_for_project(&dir);
        assert_eq!(reg.verification_commands(&dir, 1, &[]).len(), 1);
        assert_eq!(reg.verification_commands(&dir, 2, &[]).len(), 2);
        let ctx = reg.context_items(&ContextRequest { root: dir.to_string_lossy().into(), objective: "x".into(), phase: "implement".into() });
        assert!(ctx.iter().any(|c| c.id == "project-readme"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn swift_provider_returns_build_and_test_commands() {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("forge-prov-swift-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Package.swift"), "// swift-tools-version: 5.10\n").unwrap();
        let reg = ProviderRegistry::load_for_project(&dir);
        let discovered = reg.discover(&dir);
        assert!(discovered.iter().any(|d| d.provider == "swift"));
        let l1 = reg.verification_commands(&dir, 1, &[]);
        assert_eq!(l1.len(), 1);
        assert_eq!(l1[0].program, "swift");
        assert_eq!(l1[0].args, vec!["build"]);
        let l2 = reg.verification_commands(&dir, 2, &[]);
        assert_eq!(l2.len(), 2);
        assert_eq!(l2[1].args, vec!["test"]);
        let _ = std::fs::remove_dir_all(dir);
    }
}
