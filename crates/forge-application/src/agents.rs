use forge_domain::*;

use forge_store::Storage;

use serde::Deserialize;

use std::path::{Component, Path, PathBuf};

use std::sync::Arc;

const BUILTIN_PREFIX: &str = "builtin:";

/// Map Forge 2.0 dotted tool names from manifests onto the concrete tools this
/// build exposes. Unknown names are reported as warnings and never broaden
/// access.
pub fn tool_aliases(name: &str) -> &'static [&'static str] {
    match name {
        "source.inspect" => &["inspect_file"],
        "source.read" => &["read_file"],
        "source.read_many" => &["read_files"],
        "source.read_ranges" => &["read_ranges"],
        "source.symbols" => &["read_symbols"],
        "source.outline" => &["get_file_outline"],
        "source.query_data" => &["query_json"],
        "source.edit" | "source.apply_edits" => &["edit_file", "write_file"],
        "source.replace_symbol_body" | "source.edit_symbol" => &["replace_symbol_body"],
        "source.write" => &["write_file"],
        "source.search" => &["search_code"],
        "source.list" => &["list_files"],
        "source.context" => &["list_files", "search_code"],
        "source.reference" | "source.read_reference" => &["read_reference"],
        "project.get" => &["get_project_info"],
        "result.submit" => &["submit_result"],
        "verification.request" => &["run_command"],
        "codegraph.context" => &["codegraph_context"],
        "codegraph.impact" => &["codegraph_impact"],
        "engineering.context" | "engineering.explore" => &["engineering_context"],
        "engineering.impact" => &["codegraph_impact"],
        _ => &[],
    }
}

#[derive(Debug, Clone, Default)]
pub struct ToolResolution {
    pub tools: Vec<String>,
    pub warnings: Vec<String>,
}

/// Resolve an agent revision's tool requirements against the tools actually
/// available in this build. An empty requirement list means "all available".
pub fn resolve_agent_tools(revision: &AgentRevision, available: &[&str]) -> ToolResolution {
    if revision.tools.is_empty() {
        return ToolResolution {
            tools: available.iter().map(|s| s.to_string()).collect(),
            warnings: Vec::new(),
        };
    }
    let mut tools: Vec<String> = Vec::new();
    let mut warnings = Vec::new();
    for name in revision.tools.all() {
        let mut matched: Vec<String> = Vec::new();
        if available.iter().any(|a| *a == name) {
            matched.push(name.clone());
        }
        for alias in tool_aliases(&name) {
            if available.iter().any(|a| a == alias) && !matched.iter().any(|m| m == alias) {
                matched.push((*alias).to_string());
            }
        }
        if matched.is_empty() {
            warnings.push(format!(
                "tool '{name}' is not available in this build and is ignored"
            ));
        }
        for tool in matched {
            if !tools.contains(&tool) {
                tools.push(tool);
            }
        }
    }
    if !revision.tools.is_empty() {
        // Memory lookup is read-only and referenced by the injected memory hint,
        // so restricted agents keep it even when their manifest lists tools.
        for name in ["memory_search", "memory_get"] {
            if available.iter().any(|a| *a == name) && !tools.iter().any(|t| t == name) {
                tools.push(name.to_string());
            }
        }
        // MCP servers are configured by the user, not the agent manifest. Keep
        // read-only discovery/resource tools available; mcp_call is kept for
        // agents that can write/run and still enforces ToolGateway policy.
        let can_invoke_mcp = tools.iter().any(|t| {
            matches!(
                t.as_str(),
                "run_command" | "edit_file" | "write_file" | "replace_symbol_body"
            )
        });
        let mcp_tools: &[&str] = if can_invoke_mcp {
            &[
                "mcp_list_tools",
                "mcp_call",
                "mcp_list_resources",
                "mcp_read_resource",
            ]
        } else {
            &["mcp_list_tools", "mcp_list_resources", "mcp_read_resource"]
        };
        for name in mcp_tools {
            if available.iter().any(|a| a == name) && !tools.iter().any(|t| t == name) {
                tools.push((*name).to_string());
            }
        }
    }
    if tools.is_empty() && !revision.tools.is_empty() {
        warnings.push(
            "agent manifest requested tools but none are available; the session starts without tools"
                .into(),
        );
    }
    ToolResolution { tools, warnings }
}

pub fn compute_agent_revision_hash(revision: &AgentRevision) -> String {
    let mut blank = revision.clone();
    blank.content_hash.clear();
    let canonical = serde_json::to_string(&blank).unwrap_or_default();
    blake3::hash(canonical.as_bytes()).to_hex().to_string()
}

#[allow(unused_imports)]
mod manifest;
#[allow(unused_imports)]
pub(crate) use manifest::*;

#[derive(Clone)]
pub struct AgentRegistry {
    storage: Arc<Storage>,
}

impl AgentRegistry {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn storage(&self) -> &Arc<Storage> {
        &self.storage
    }

    /// Seed built-in agents derived from the previous worker profile set if they
    /// do not exist yet. Safe to call repeatedly.
    pub fn ensure_builtins(&self) -> Result<usize, ForgeError> {
        let now = now_millis();
        let mut inserted = 0usize;
        for (definition, revision) in builtin_agents(now) {
            if self
                .storage
                .get_agent_definition(definition.id.as_str())?
                .is_some()
            {
                continue;
            }
            let manifest_json = serde_json::to_string(&revision)?;
            match self
                .storage
                .insert_agent_with_revision(&definition, &revision, &manifest_json)
            {
                Ok(()) => inserted += 1,
                Err(err) => {
                    // Another process may have seeded the same builtin concurrently.
                    if self
                        .storage
                        .get_agent_definition(definition.id.as_str())?
                        .is_some()
                    {
                        continue;
                    }
                    return Err(err.into());
                }
            }
        }
        Ok(inserted)
    }

    fn lookup_exact(&self, id: &str) -> Result<Option<AgentDefinition>, ForgeError> {
        Ok(self.storage.get_agent_definition(id)?)
    }

    fn lookup_with_alias(&self, id: &str) -> Result<Option<AgentDefinition>, ForgeError> {
        if let Some(def) = self.lookup_exact(id)? {
            return Ok(Some(def));
        }
        if !id.starts_with(BUILTIN_PREFIX) {
            return Ok(self.lookup_exact(&format!("{BUILTIN_PREFIX}{id}"))?);
        }
        Ok(None)
    }

    pub fn get(&self, id: &str) -> Result<AgentDefinition, ForgeError> {
        self.lookup_with_alias(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("agent not found: {id}")))
    }

    pub fn get_exact(&self, id: &str) -> Result<AgentDefinition, ForgeError> {
        self.lookup_exact(id)?
            .ok_or_else(|| ForgeError::InvalidInput(format!("agent not found: {id}")))
    }

    pub fn list(&self, include_archived: bool) -> Result<Vec<AgentDefinition>, ForgeError> {
        Ok(self.storage.list_agent_definitions(include_archived)?)
    }

    pub fn active_revision(&self, id: &str) -> Result<AgentRevision, ForgeError> {
        let def = self.get(id)?;
        self.revision(def.id.as_str(), def.active_revision)
    }

    pub fn revision(&self, id: &str, revision: u64) -> Result<AgentRevision, ForgeError> {
        let def = self.get(id)?;
        self.storage
            .get_agent_revision(def.id.as_str(), revision)?
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!("agent revision not found: {}@{revision}", def.id))
            })
    }

    pub fn revision_summaries(&self, id: &str) -> Result<Vec<AgentRevisionSummary>, ForgeError> {
        let def = self.get(id)?;
        let mut out = Vec::new();
        for rev in self.storage.list_agent_revisions(def.id.as_str())? {
            if let Some(revision) = self.storage.get_agent_revision(def.id.as_str(), rev)? {
                out.push(AgentRevisionSummary::from(&revision));
            }
        }
        Ok(out)
    }

    pub fn create_from_manifest(
        &self,
        manifest_path: &Path,
        source: &str,
    ) -> Result<(AgentDefinition, AgentRevision, Vec<String>), ForgeError> {
        let (manifest_file, base_dir) = if manifest_path.is_dir() {
            (
                manifest_path.join("agent.toml"),
                manifest_path.to_path_buf(),
            )
        } else {
            let file = manifest_path.to_path_buf();
            let base = file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            (file, base)
        };
        let text = std::fs::read_to_string(&manifest_file).map_err(|e| {
            ForgeError::InvalidInput(format!(
                "cannot read manifest {}: {e}",
                manifest_file.display()
            ))
        })?;
        self.create_from_toml(&text, &base_dir, None, source)
    }

    pub fn create_from_toml(
        &self,
        manifest_text: &str,
        base_dir: &Path,
        override_id: Option<&str>,
        source: &str,
    ) -> Result<(AgentDefinition, AgentRevision, Vec<String>), ForgeError> {
        let raw = parse_manifest_text(manifest_text, base_dir)?;
        let agent_id = override_id
            .map(|s| s.trim().to_string())
            .or_else(|| raw.agent.id.clone().map(|s| s.trim().to_string()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ForgeError::InvalidInput("[agent].id is required (or pass --id)".into())
            })?;
        validate_agent_id(&agent_id)?;
        if self.storage.get_agent_definition(&agent_id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!(
                "agent already exists: {agent_id} (use update or duplicate)"
            )));
        }
        let now = now_millis();
        let revision = build_revision(raw, base_dir, &agent_id, 1, None, source, now)?;
        let definition = AgentDefinition {
            id: revision.agent_id.clone(),
            name: revision.identity.name.clone(),
            description: revision.identity.description.clone(),
            active_revision: 1,
            status: AgentDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let manifest_json = serde_json::to_string(&revision)?;
        self.storage
            .insert_agent_with_revision(&definition, &revision, &manifest_json)?;
        let warnings = manifest_warnings(&revision);
        Ok((definition, revision, warnings))
    }

    pub fn update_from_manifest(
        &self,
        agent_id: &str,
        manifest_path: &Path,
    ) -> Result<(AgentRevision, Vec<String>), ForgeError> {
        let (manifest_file, base_dir) = if manifest_path.is_dir() {
            (
                manifest_path.join("agent.toml"),
                manifest_path.to_path_buf(),
            )
        } else {
            let file = manifest_path.to_path_buf();
            let base = file
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from("."));
            (file, base)
        };
        let text = std::fs::read_to_string(&manifest_file).map_err(|e| {
            ForgeError::InvalidInput(format!(
                "cannot read manifest {}: {e}",
                manifest_file.display()
            ))
        })?;
        self.update_from_toml(agent_id, &text, &base_dir)
    }

    pub fn update_from_toml(
        &self,
        agent_id: &str,
        manifest_text: &str,
        base_dir: &Path,
    ) -> Result<(AgentRevision, Vec<String>), ForgeError> {
        let def = self.get_exact(agent_id)?;
        let raw = parse_manifest_text(manifest_text, base_dir)?;
        if let Some(manifest_id) = raw
            .agent
            .id
            .as_deref()
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            if manifest_id != def.id.as_str() {
                return Err(ForgeError::InvalidInput(format!(
                    "manifest id '{manifest_id}' does not match target agent '{}'",
                    def.id
                )));
            }
        }
        let now = now_millis();
        let next = self.storage.latest_agent_revision_number(def.id.as_str())? + 1;
        let revision = build_revision(
            raw,
            base_dir,
            def.id.as_str(),
            next,
            Some(def.active_revision),
            "user",
            now,
        )?;
        let manifest_json = serde_json::to_string(&revision)?;
        self.storage.insert_agent_revision_and_activate(
            &revision,
            &manifest_json,
            &revision.identity.name,
            &revision.identity.description,
            now,
        )?;
        let warnings = manifest_warnings(&revision);
        Ok((revision, warnings))
    }

    pub fn duplicate(
        &self,
        agent_id: &str,
        new_id: &str,
        new_name: Option<&str>,
    ) -> Result<AgentDefinition, ForgeError> {
        validate_agent_id(new_id)?;
        let source_def = self.get(agent_id)?;
        if self.storage.get_agent_definition(new_id)?.is_some() {
            return Err(ForgeError::InvalidInput(format!(
                "agent already exists: {new_id}"
            )));
        }
        let mut revision = self.active_revision(source_def.id.as_str())?;
        let now = now_millis();
        revision.agent_id = AgentId::from(new_id);
        revision.revision = 1;
        revision.parent_revision = None;
        revision.source = "duplicate".into();
        revision.created_at = now;
        if let Some(name) = new_name.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            revision.identity.name = name.to_string();
        } else {
            revision.identity.name = format!("{} Copy", revision.identity.name);
        }
        revision.content_hash = compute_agent_revision_hash(&revision);
        let definition = AgentDefinition {
            id: revision.agent_id.clone(),
            name: revision.identity.name.clone(),
            description: revision.identity.description.clone(),
            active_revision: 1,
            status: AgentDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let manifest_json = serde_json::to_string(&revision)?;
        self.storage
            .insert_agent_with_revision(&definition, &revision, &manifest_json)?;
        Ok(definition)
    }

    pub fn activate_revision(
        &self,
        agent_id: &str,
        revision: u64,
    ) -> Result<AgentDefinition, ForgeError> {
        let def = self.get_exact(agent_id)?;
        if self
            .storage
            .get_agent_revision(def.id.as_str(), revision)?
            .is_none()
        {
            return Err(ForgeError::InvalidInput(format!(
                "agent revision not found: {}@{revision}",
                def.id
            )));
        }
        let now = now_millis();
        self.storage
            .set_agent_active_revision(def.id.as_str(), revision, now)?;
        self.get_exact(agent_id)
    }

    pub fn archive(&self, agent_id: &str) -> Result<(), ForgeError> {
        let def = self.get_exact(agent_id)?;
        let now = now_millis();
        let changed =
            self.storage
                .set_agent_status(def.id.as_str(), AgentDefinitionStatus::Archived, now)?;
        if !changed {
            return Err(ForgeError::InvalidInput(format!(
                "agent not found: {agent_id}"
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "agents_tests.rs"]
mod tests;
