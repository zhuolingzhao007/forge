//! Plugin-contributed tools and gateway hooks.
//!
//! Core [`crate::ToolGateway`] knows only the built-in tool implementations.
//! Everything plugin-provided (Context Mode's `ctx_*` tools, prompt
//! instructions, large-read caps, command-output indexing) is discovered from
//! [`forge_plugins::PluginRegistry`] manifests and routed through the registered
//! [`ToolPlugin`] implementations.

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use forge_plugins::PluginRegistry;
use serde_json::Value;

#[path = "plugin_runtime.rs"]
mod plugin_runtime;
use plugin_runtime::{ExternalProcess, ExternalProcesses};

use crate::tools_context::{
    context_mode_network_hint, CONTEXT_COMMAND_PREVIEW_BYTES, CONTEXT_OUTPUT_CAP,
    CONTEXT_READ_CAP_BYTES,
};
use crate::{ToolExecuteResult, ToolFailure, ToolGateway};

#[path = "plugin_codegraph.rs"]
mod plugin_codegraph;
#[path = "plugin_reserved.rs"]
mod plugin_reserved;

/// Output transformation returned by a plugin after a command ran.
pub(crate) struct CommandOutputRewrite {
    pub stdout: String,
    pub stderr: String,
    pub note: Option<String>,
    pub context_meta: Option<forge_store::ContextSourceRecord>,
    pub indexed: bool,
}

/// A plugin implementation for tools declared in its manifest.
#[async_trait]
pub(crate) trait ToolPlugin: Send + Sync {
    fn plugin_id(&self) -> &str;

    /// Tool names this implementation handles.
    fn tools(&self) -> Vec<&'static str>;

    async fn execute(
        &self,
        gateway: &ToolGateway,
        name: &str,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure>;

    /// Reject a full-file `read_file` over the plugin's cap (offset/limit unset).
    fn full_read_rejection(
        &self,
        _rel: &str,
        _bytes: u64,
        _exec_hint: bool,
    ) -> Option<ToolFailure> {
        None
    }

    /// Reject a command before running it.
    fn command_rejection(&self, _program: &str, _args: &[String]) -> Option<ToolFailure> {
        None
    }

    /// Post-process a finished command output (index large output, shorten preview).
    async fn rewrite_command_output(
        &self,
        _gateway: &ToolGateway,
        _label: &str,
        _combined: &str,
        _stdout: &str,
        _stderr: &str,
    ) -> Option<CommandOutputRewrite> {
        None
    }
}

const CONTEXT_MODE_TOOLS: &[&str] = &[
    "ctx_execute",
    "ctx_batch",
    "ctx_index",
    "ctx_search",
    "ctx_resume",
    "ctx_stats",
    "ctx_doctor",
    "ctx_purge",
];

struct ContextModePlugin;

#[async_trait]
impl ToolPlugin for ContextModePlugin {
    fn plugin_id(&self) -> &str {
        "context-mode"
    }

    fn tools(&self) -> Vec<&'static str> {
        CONTEXT_MODE_TOOLS.to_vec()
    }

    async fn execute(
        &self,
        gateway: &ToolGateway,
        name: &str,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        gateway.execute_context_tool(name, args, session_id).await
    }

    fn full_read_rejection(&self, rel: &str, bytes: u64, exec_hint: bool) -> Option<ToolFailure> {
        if bytes <= CONTEXT_READ_CAP_BYTES {
            return None;
        }
        let hint = if exec_hint {
            ", or ctx_execute to extract only what you need"
        } else {
            ""
        };
        Some(ToolFailure::new(
            "CONTEXT_MODE",
            format!(
                "Context Mode: {rel} is {bytes} bytes (over the {CONTEXT_READ_CAP_BYTES} B full-read cap). Use ctx_index {{\"path\":\"{rel}\"}} then ctx_search{hint}; read_ranges or read_file with offset/limit is still allowed."
            ),
        ))
    }

    fn command_rejection(&self, program: &str, args: &[String]) -> Option<ToolFailure> {
        context_mode_network_hint(program, args).map(|hint| ToolFailure::new("CONTEXT_MODE", hint))
    }

    async fn rewrite_command_output(
        &self,
        gateway: &ToolGateway,
        label: &str,
        combined: &str,
        stdout: &str,
        stderr: &str,
    ) -> Option<CommandOutputRewrite> {
        if combined.len() <= CONTEXT_OUTPUT_CAP
            || (stdout.trim().is_empty() && stderr.trim().is_empty())
        {
            return None;
        }
        let tail_out = crate::helpers::truncate_output_limit(stdout, CONTEXT_COMMAND_PREVIEW_BYTES);
        let tail_err = crate::helpers::truncate_output_limit(stderr, CONTEXT_COMMAND_PREVIEW_BYTES);
        match gateway.index_context_text(
            label,
            "command",
            combined,
            tail_out.len() + tail_err.len(),
        ) {
            Ok(source) => {
                let note = format!(
                    "[context-mode] full output {} B indexed as \"{}\" ({} chunks, source {}); only a short tail preview is in context. Use ctx_search to query the full output.",
                    source.bytes, source.label, source.chunks, source.id
                );
                Some(CommandOutputRewrite {
                    stdout: tail_out,
                    stderr: tail_err,
                    note: Some(note),
                    context_meta: Some(source),
                    indexed: true,
                })
            }
            Err(err) => Some(CommandOutputRewrite {
                stdout: stdout.to_string(),
                stderr: stderr.to_string(),
                note: Some(format!(
                    "[context-mode] failed to index output: {}",
                    err.message
                )),
                context_meta: None,
                indexed: false,
            }),
        }
    }
}

/// Enabled plugins plus their host-side implementations.
pub struct PluginTools {
    registry: PluginRegistry,
    providers: BTreeMap<String, Arc<dyn ToolPlugin>>,
    external: Arc<ExternalProcesses>,
}

impl fmt::Debug for PluginTools {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let external: Vec<String> = self
            .external
            .lock()
            .map(|map| map.keys().cloned().collect())
            .unwrap_or_default();
        f.debug_struct("PluginTools")
            .field("registry", &self.registry)
            .field("external", &external)
            .finish()
    }
}

impl PluginTools {
    /// Load manifests and enable state from `<data_dir>`.
    pub fn load(data_dir: &Path) -> Arc<Self> {
        Self::from_registry(PluginRegistry::load(data_dir))
    }

    /// Wrap an already-loaded registry with the built-in plugin implementations.
    pub fn from_registry(registry: PluginRegistry) -> Arc<Self> {
        let mut providers: BTreeMap<String, Arc<dyn ToolPlugin>> = BTreeMap::new();
        let context_mode = ContextModePlugin;
        providers.insert(
            context_mode.plugin_id().to_string(),
            Arc::new(context_mode) as Arc<dyn ToolPlugin>,
        );
        let codegraph = plugin_codegraph::CodeGraphPlugin;
        providers.insert(
            codegraph.plugin_id().to_string(),
            Arc::new(codegraph) as Arc<dyn ToolPlugin>,
        );
        Arc::new(Self {
            registry,
            providers,
            external: Arc::new(Mutex::new(BTreeMap::new())),
        })
    }

    /// Builtin plugins at their manifest defaults (no disk state).
    pub fn builtin_default() -> Arc<Self> {
        Self::from_registry(PluginRegistry::builtin_with_enabled(&[]))
    }

    /// Builtin plugins with explicit enable overrides (no disk state).
    pub fn builtin_with_enabled(enabled_ids: &[&str]) -> Arc<Self> {
        Self::from_registry(PluginRegistry::builtin_with_enabled(enabled_ids))
    }

    pub fn registry(&self) -> &PluginRegistry {
        &self.registry
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        self.registry.is_enabled(id)
    }

    pub fn enabled_ids(&self) -> Vec<String> {
        self.registry.enabled_ids()
    }

    /// Concatenated instructions from enabled plugins.
    pub fn instructions(&self) -> String {
        self.registry.enabled_instructions()
    }

    /// Append enabled plugins' instructions to a prompt block when non-empty.
    pub fn append_instructions(&self, prompt: &mut String) {
        let extra = self.instructions();
        if !extra.is_empty() {
            prompt.push_str("\n\n");
            prompt.push_str(&extra);
        }
    }

    /// Tools contributed by enabled plugins; skips exec tools when `!allow_exec`.
    pub fn advertised_tools(&self, allow_exec: bool) -> Vec<String> {
        plugin_reserved::advertised_tools(self, allow_exec)
    }

    pub(crate) fn providers(&self) -> &BTreeMap<String, Arc<dyn ToolPlugin>> {
        &self.providers
    }

    /// Custom tool schemas to forward to the model runtime for enabled plugins.
    pub fn custom_tool_schemas(&self) -> Vec<forge_protocol::runtime::CustomToolSchema> {
        plugin_reserved::custom_tool_schemas(self)
    }

    /// Append enabled plugin tools not already present in `tools`.
    pub fn extend_tools(&self, tools: &mut Vec<String>, allow_exec: bool) {
        for name in self.advertised_tools(allow_exec) {
            if !tools.iter().any(|existing| existing == &name) {
                tools.push(name);
            }
        }
    }

    /// Error codes used when a plugin's tool is called while disabled.
    pub fn disabled_error_codes(&self) -> Vec<String> {
        self.registry.enabled_disabled_codes()
    }

    pub(crate) fn gate(&self, name: &str) -> Option<ToolExecuteResult> {
        let owner = plugin_reserved::owner_for(self, name)?;
        if self.registry.is_enabled(&owner.manifest.id) {
            return None;
        }
        Some(ToolExecuteResult::failure(
            &owner.manifest.disabled_code,
            owner.manifest.disabled_message.clone(),
        ))
    }

    pub(crate) fn claims(&self, name: &str) -> bool {
        if plugin_reserved::core_tool(name) {
            return false;
        };
        let Some(owner) = plugin_reserved::owner_for(self, name) else {
            return false;
        };
        if !self.registry.is_enabled(&owner.manifest.id) {
            return false;
        }
        if self
            .providers
            .get(&owner.manifest.id)
            .is_some_and(|provider| provider.tools().iter().any(|tool| *tool == name))
        {
            return true;
        }
        owner.manifest.runtime.is_some() && owner.manifest.tool(name).is_some()
    }

    pub(crate) async fn execute(
        &self,
        gateway: &ToolGateway,
        name: &str,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        if plugin_reserved::core_tool(name) {
            return Err(ToolFailure::new(
                "UNKNOWN_TOOL",
                format!("unknown tool: {name}"),
            ));
        }
        let owner = plugin_reserved::owner_for(self, name);
        if let Some(owner) = owner {
            if self.registry.is_enabled(&owner.manifest.id) {
                if let Some(provider) = self.providers.get(&owner.manifest.id) {
                    return provider.execute(gateway, name, args, session_id).await;
                }
                if owner.manifest.runtime.is_some() && owner.manifest.tool(name).is_some() {
                    return self.execute_external(owner, name, args, session_id).await;
                }
            }
        }
        Err(ToolFailure::new(
            "UNKNOWN_TOOL",
            format!("unknown tool: {name}"),
        ))
    }

    async fn execute_external(
        &self,
        owner: &forge_plugins::PluginEntry,
        name: &str,
        args: Value,
        session_id: &str,
    ) -> Result<ToolExecuteResult, ToolFailure> {
        let id = owner.manifest.id.clone();
        let manifest = owner.manifest.clone();
        let data_dir = self.registry.data_dir().to_path_buf();
        let plugin_dir = self
            .registry
            .plugin_dir(&id)
            .unwrap_or_else(|| data_dir.join("plugins").join(&id));
        let config = self.registry.config_for(&id);
        let processes = Arc::clone(&self.external);
        let tool_name = name.to_string();
        let session = session_id.to_string();
        let joined = tokio::task::spawn_blocking(move || {
            let mut map = processes
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let process = map.entry(id.clone()).or_insert_with(move || {
                ExternalProcess::new(id, manifest, plugin_dir, data_dir, config)
            });
            process.execute(&tool_name, args, &session)
        })
        .await;
        match joined {
            Ok(Ok(result)) => Ok(result),
            Ok(Err(err)) => Err(err.into_failure()),
            Err(err) => Err(ToolFailure::new(
                "PLUGIN_ERROR",
                format!("plugin task failed: {err}"),
            )),
        }
    }

    pub(crate) fn full_read_rejection(
        &self,
        rel: &str,
        bytes: u64,
        exec_hint: bool,
    ) -> Option<ToolFailure> {
        for (id, provider) in &self.providers {
            if !self.registry.is_enabled(id) {
                continue;
            }
            if let Some(failure) = provider.full_read_rejection(rel, bytes, exec_hint) {
                return Some(failure);
            }
        }
        None
    }

    pub(crate) fn command_rejection(&self, program: &str, args: &[String]) -> Option<ToolFailure> {
        for (id, provider) in &self.providers {
            if !self.registry.is_enabled(id) {
                continue;
            }
            if let Some(failure) = provider.command_rejection(program, args) {
                return Some(failure);
            }
        }
        None
    }

    pub(crate) async fn rewrite_command_output(
        &self,
        gateway: &ToolGateway,
        label: &str,
        combined: &str,
        stdout: &str,
        stderr: &str,
    ) -> Option<CommandOutputRewrite> {
        for (id, provider) in &self.providers {
            if !self.registry.is_enabled(id) {
                continue;
            }
            if let Some(rewrite) = provider
                .rewrite_command_output(gateway, label, combined, stdout, stderr)
                .await
            {
                return Some(rewrite);
            }
        }
        None
    }
}
