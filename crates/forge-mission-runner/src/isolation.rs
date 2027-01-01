//! Isolation modes, provider trait, and plugin-driven provider registry.
//!
//! Core ships `shared` (direct workspace) and `worktree` (git worktree) as
//! built-in providers. Additional isolation modes (e.g. LayerFS) are declared
//! by plugin manifests and resolved through [`IsolationRegistry`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use forge_plugins::PluginRegistry;
use forge_workspace::{find_layerfs, LayerFs, LayerWorkspace};

/// Normalized isolation mode name (`auto`, `shared`, `worktree`, or a plugin mode).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IsolationMode(String);

impl IsolationMode {
    /// Parse and normalize a user/planner supplied isolation name.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let normalized = raw.trim().to_ascii_lowercase();
        let value = if normalized.is_empty() || normalized == "cow" {
            "auto".to_string()
        } else {
            normalized
        };
        if !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(format!("unsupported isolation '{raw}'"));
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn auto() -> Self {
        Self("auto".to_string())
    }

    pub fn shared() -> Self {
        Self("shared".to_string())
    }

    pub fn worktree() -> Self {
        Self("worktree".to_string())
    }
}

impl Default for IsolationMode {
    fn default() -> Self {
        Self::auto()
    }
}

/// Inputs a provider needs to acquire a workspace lease.
pub struct IsolationRequest<'a> {
    pub data_dir: &'a Path,
    pub project_root: &'a Path,
    pub writes: bool,
}

/// An isolation backend (built-in or registered from a plugin manifest).
#[async_trait]
pub trait IsolationProvider: Send + Sync {
    /// Canonical mode name (lowercase).
    fn mode(&self) -> &str;

    /// Additional accepted aliases.
    fn aliases(&self) -> &[String] {
        &[]
    }

    /// Higher priority providers are preferred by `auto` when available.
    fn priority(&self) -> u32 {
        0
    }

    /// Whether this provider can be used in the current environment.
    fn available(&self) -> bool {
        true
    }

    /// Human-readable reason returned when [`Self::available`] is false.
    fn unavailable_reason(&self) -> String {
        format!("isolation provider '{}' is unavailable", self.mode())
    }

    /// Acquire a workspace lease for one attempt.
    async fn acquire(&self, request: &IsolationRequest<'_>) -> Result<TaskWorkspace, String>;
}

/// Resolved providers for the current enabled plugin set.
#[derive(Clone, Default)]
pub struct IsolationRegistry {
    providers: Vec<Arc<dyn IsolationProvider>>,
    auto_providers: Vec<Arc<dyn IsolationProvider>>,
    disabled: Vec<UnavailableMode>,
    unsupported: Vec<UnavailableMode>,
    has_enabled_layerfs_cli: bool,
    errors: Vec<String>,
}

#[derive(Clone)]
struct UnavailableMode {
    plugin_id: String,
    mode: String,
    aliases: Vec<String>,
    protocol: String,
}

impl IsolationRegistry {
    /// Build the provider list from built-in providers plus enabled plugin manifests.
    pub fn from_plugins(registry: &PluginRegistry) -> Self {
        let mut built = Self::default();
        built
            .providers
            .push(Arc::new(SharedProvider) as Arc<dyn IsolationProvider>);
        built
            .providers
            .push(Arc::new(WorktreeProvider) as Arc<dyn IsolationProvider>);

        let mut plugin_providers: Vec<Arc<dyn IsolationProvider>> = Vec::new();
        for decl in registry.isolation_modes() {
            let mode = decl.mode.trim().to_ascii_lowercase();
            let aliases: Vec<String> = decl
                .aliases
                .iter()
                .map(|a| a.trim().to_ascii_lowercase())
                .filter(|a| !a.is_empty())
                .collect();
            if !decl.enabled {
                built.disabled.push(UnavailableMode {
                    plugin_id: decl.plugin_id,
                    mode,
                    aliases,
                    protocol: decl.protocol,
                });
                continue;
            }
            if mode.is_empty() {
                built.errors.push(format!(
                    "isolation plugin '{}' declares an empty isolation mode",
                    decl.plugin_id
                ));
                continue;
            }
            if decl.protocol == "layerfs-cli" {
                built.has_enabled_layerfs_cli = true;
                let provider: Arc<dyn IsolationProvider> =
                    Arc::new(LayerFsProvider::new(mode, aliases, decl.priority));
                built.auto_providers.push(provider.clone());
                plugin_providers.push(provider);
            } else {
                let message = format!(
                    "isolation plugin '{}' declares unsupported protocol '{}' for mode '{}'",
                    decl.plugin_id, decl.protocol, mode
                );
                built.errors.push(message);
                built.unsupported.push(UnavailableMode {
                    plugin_id: decl.plugin_id,
                    mode,
                    aliases,
                    protocol: decl.protocol,
                });
            }
        }
        plugin_providers.sort_by(|a, b| a.mode().cmp(b.mode()));
        built.providers.extend(plugin_providers);
        built
    }

    /// Resolve a requested mode to a concrete provider.
    pub fn resolve(&self, mode: &IsolationMode) -> Result<Arc<dyn IsolationProvider>, String> {
        if mode.as_str() == "auto" {
            let mut candidates: Vec<&Arc<dyn IsolationProvider>> =
                self.auto_providers.iter().collect();
            candidates.sort_by(|a, b| {
                b.priority()
                    .cmp(&a.priority())
                    .then_with(|| a.mode().cmp(b.mode()))
            });
            if let Some(provider) = candidates.into_iter().find(|p| p.available()) {
                return Ok(provider.clone());
            }
            if std::env::var_os("FORGE_REQUIRE_LAYERFS").is_some() && self.has_enabled_layerfs_cli {
                return Err("FORGE_REQUIRE_LAYERFS is set but layerfs was not found".to_string());
            }
            return Ok(Arc::new(SharedProvider));
        }

        let requested = mode.as_str().to_ascii_lowercase();
        if let Some(provider) = self
            .providers
            .iter()
            .find(|p| provider_matches(p.as_ref(), &requested))
        {
            if provider.available() {
                return Ok(provider.clone());
            }
            return Err(provider.unavailable_reason());
        }
        if let Some(entry) = self.disabled.iter().find(|entry| entry.matches(&requested)) {
            return Err(format!(
                "isolation plugin '{}' is disabled; enable plugin '{}'",
                entry.plugin_id, entry.plugin_id
            ));
        }
        if let Some(entry) = self
            .unsupported
            .iter()
            .find(|entry| entry.matches(&requested))
        {
            return Err(format!(
                "isolation plugin '{}' declares unsupported protocol '{}' for mode '{}'",
                entry.plugin_id, entry.protocol, entry.mode
            ));
        }
        Err(format!(
            "unknown isolation mode '{}'; available modes: {}",
            mode.as_str(),
            self.modes().join(", ")
        ))
    }

    /// Mode names of all registered providers (built-ins first, then plugins).
    pub fn modes(&self) -> Vec<String> {
        self.providers
            .iter()
            .map(|p| p.mode().to_string())
            .collect()
    }

    /// Manifest/provider problems collected while building the registry.
    pub fn errors(&self) -> &[String] {
        &self.errors
    }
}

impl UnavailableMode {
    fn matches(&self, requested: &str) -> bool {
        self.mode == requested || self.aliases.iter().any(|alias| alias == requested)
    }
}

fn provider_matches(provider: &dyn IsolationProvider, requested: &str) -> bool {
    provider.mode().to_ascii_lowercase() == requested
        || provider
            .aliases()
            .iter()
            .any(|alias| alias.to_ascii_lowercase() == requested)
}

struct SharedProvider;

#[async_trait]
impl IsolationProvider for SharedProvider {
    fn mode(&self) -> &str {
        "shared"
    }

    async fn acquire(&self, request: &IsolationRequest<'_>) -> Result<TaskWorkspace, String> {
        Ok(TaskWorkspace::Direct(request.project_root.to_path_buf()))
    }
}

struct WorktreeProvider;

#[async_trait]
impl IsolationProvider for WorktreeProvider {
    fn mode(&self) -> &str {
        "worktree"
    }

    async fn acquire(&self, request: &IsolationRequest<'_>) -> Result<TaskWorkspace, String> {
        if !request.writes {
            return Ok(TaskWorkspace::Direct(request.project_root.to_path_buf()));
        }
        let data_dir = request.data_dir.to_path_buf();
        let project_root = request.project_root.to_path_buf();
        let workspace = tokio::task::spawn_blocking(move || {
            crate::worktree_ws::GitWorktreeWorkspace::acquire(&data_dir, &project_root)
        })
        .await
        .map_err(|e| e.to_string())??;
        Ok(TaskWorkspace::GitWorktree(workspace))
    }
}

struct LayerFsProvider {
    mode: String,
    aliases: Vec<String>,
    priority: u32,
}

impl LayerFsProvider {
    fn new(mode: String, aliases: Vec<String>, priority: u32) -> Self {
        Self {
            mode,
            aliases,
            priority,
        }
    }
}

#[async_trait]
impl IsolationProvider for LayerFsProvider {
    fn mode(&self) -> &str {
        &self.mode
    }

    fn aliases(&self) -> &[String] {
        &self.aliases
    }

    fn priority(&self) -> u32 {
        self.priority
    }

    fn available(&self) -> bool {
        find_layerfs().is_some()
    }

    fn unavailable_reason(&self) -> String {
        "未找到 layerfs 命令（可设置 FORGE_LAYERFS_BIN）".to_string()
    }

    async fn acquire(&self, request: &IsolationRequest<'_>) -> Result<TaskWorkspace, String> {
        let cli = find_layerfs().ok_or_else(|| self.unavailable_reason())?;
        let data_dir = request.data_dir.to_path_buf();
        let root = request.project_root.to_path_buf();
        let workspace = tokio::task::spawn_blocking(move || -> Result<LayerWorkspace, String> {
            let layerfs = LayerFs::new(cli, &data_dir, &root)
                .map_err(|e| format!("创建 LayerFS 工作区失败：{e}"))?;
            layerfs
                .acquire()
                .map_err(|e| format!("创建 LayerFS 工作区失败：{e}"))
        })
        .await
        .map_err(|e| format!("创建 LayerFS 工作区失败：{e}"))??;
        Ok(TaskWorkspace::LayerFs(workspace))
    }
}

/// Workspace lease held by one running Mission attempt.
pub enum TaskWorkspace {
    Direct(PathBuf),
    LayerFs(LayerWorkspace),
    GitWorktree(crate::worktree_ws::GitWorktreeWorkspace),
}

impl TaskWorkspace {
    /// Acquire a workspace through the resolved isolation provider.
    pub async fn acquire_async(
        registry: &IsolationRegistry,
        mode: &IsolationMode,
        data_dir: &Path,
        project_root: &Path,
        writes: bool,
    ) -> Result<Self, String> {
        // Read-only and report-only attempts never write, so they run directly
        // in the project root without requiring an isolation provider.
        if !writes {
            return Ok(Self::Direct(project_root.to_path_buf()));
        }
        let provider = registry.resolve(mode)?;
        provider
            .acquire(&IsolationRequest {
                data_dir,
                project_root,
                writes,
            })
            .await
    }

    /// Resolve the profile's plugins + isolation mode and acquire its workspace.
    pub async fn acquire_for_profile(
        profile: &crate::ExecutionProfile,
        data_dir: &Path,
        project_root: &Path,
        writes: bool,
    ) -> Result<Self, String> {
        let registry = IsolationRegistry::from_plugins(profile.plugins.registry());
        Self::acquire_async(
            &registry,
            &profile.isolation,
            data_dir,
            project_root,
            writes,
        )
        .await
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::Direct(p) => p.as_path(),
            Self::LayerFs(w) => w.path(),
            Self::GitWorktree(w) => w.path(),
        }
    }

    pub fn is_isolated(&self) -> bool {
        !matches!(self, Self::Direct(_))
    }
}
