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
        "source.edit" | "source.apply_edits" => &["edit_file"],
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

fn validate_agent_id(id: &str) -> Result<(), ForgeError> {
    let id = id.trim();
    if id.is_empty() || id.len() > 128 {
        return Err(ForgeError::InvalidInput(
            "agent id must be 1-128 characters".into(),
        ));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(ForgeError::InvalidInput(format!(
            "agent id '{id}' may only contain letters, digits, '.', '_', '-' and ':'"
        )));
    }
    Ok(())
}

fn read_instruction_source(base_dir: &Path, source: &str) -> Result<String, ForgeError> {
    let rel = Path::new(source);
    if rel.is_absolute()
        || rel
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir | Component::Prefix(_)))
    {
        return Err(ForgeError::InvalidInput(format!(
            "instructions source must be a relative path inside the manifest directory: {source}"
        )));
    }
    let base_canonical = base_dir
        .canonicalize()
        .map_err(|e| ForgeError::InvalidInput(format!("manifest directory {}: {e}", base_dir.display())))?;
    let path = base_canonical.join(rel);
    let canonical = path.canonicalize().map_err(|e| {
        ForgeError::InvalidInput(format!("instructions file {}: {e}", path.display()))
    })?;
    if !canonical.starts_with(&base_canonical) {
        return Err(ForgeError::InvalidInput(format!(
            "instructions source escapes manifest directory: {source}"
        )));
    }
    if !canonical.is_file() {
        return Err(ForgeError::InvalidInput(format!(
            "instructions source is not a file: {source}"
        )));
    }
    Ok(std::fs::read_to_string(&canonical)?)
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    agent: RawAgentSection,
    #[serde(default)]
    instructions: RawInstructions,
    #[serde(default)]
    model: RawModel,
    #[serde(default)]
    capabilities: RawCapabilities,
    #[serde(default)]
    skills: RawSkills,
    #[serde(default)]
    knowledge: RawKnowledge,
    #[serde(default)]
    tools: RawTools,
    #[serde(default)]
    context: RawContext,
    #[serde(default)]
    collaboration: RawCollaboration,
    #[serde(default)]
    evolution: RawEvolution,
}

#[derive(Debug, Deserialize, Default)]
struct RawAgentSection {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    role: Option<String>,
    #[serde(default)]
    avatar: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawInstructions {
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawModel {
    #[serde(default)]
    strategy: Option<String>,
    #[serde(default)]
    preferred_tier: Option<String>,
    #[serde(default)]
    allow_fallback: Option<bool>,
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawCapabilities {
    #[serde(default)]
    provides: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawSkills {
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    optional: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawTools {
    #[serde(default)]
    required: Vec<String>,
    #[serde(default)]
    optional: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawKnowledge {
    #[serde(default)]
    sources: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
struct RawContext {
    #[serde(default)]
    max_initial_tokens: Option<usize>,
    #[serde(default)]
    max_knowledge_tokens: Option<usize>,
    #[serde(default)]
    max_source_tokens: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
struct RawCollaboration {
    #[serde(default)]
    can_delegate: Option<bool>,
    #[serde(default)]
    can_request_help: Option<bool>,
    #[serde(default)]
    can_review: Option<bool>,
    #[serde(default)]
    can_propose_contracts: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
struct RawEvolution {
    #[serde(default)]
    collect_observations: Option<bool>,
    #[serde(default)]
    allow_candidate_generation: Option<bool>,
    #[serde(default)]
    automatic_promotion: Option<bool>,
}

fn build_revision(
    raw: RawManifest,
    base_dir: &Path,
    agent_id: &str,
    revision: u64,
    parent_revision: Option<u64>,
    source: &str,
    created_at: i64,
) -> Result<AgentRevision, ForgeError> {
    validate_agent_id(agent_id)?;
    let name = raw
        .agent
        .name
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ForgeError::InvalidInput("[agent].name is required".into()))?;
    let description = raw.agent.description.unwrap_or_default().trim().to_string();
    let identity = AgentIdentity {
        name,
        version: raw
            .agent
            .version
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "1.0.0".into()),
        description: description.clone(),
        role: raw.agent.role.map(|r| r.trim().to_string()).filter(|r| !r.is_empty()),
        avatar: raw.agent.avatar.map(|r| r.trim().to_string()).filter(|r| !r.is_empty()),
    };
    let mut instructions = raw.instructions.text.unwrap_or_default();
    if let Some(source_path) = raw
        .instructions
        .source
        .as_deref()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        let body = read_instruction_source(base_dir, source_path)?;
        if !instructions.trim().is_empty() {
            instructions.push_str("\n\n");
        }
        instructions.push_str(&body);
    }
    let mut capabilities: Vec<CapabilityBinding> = Vec::new();
    for capability in raw.capabilities.provides {
        let capability = capability.trim().to_string();
        if capability.is_empty() || capabilities.iter().any(|c| c.capability == capability) {
            continue;
        }
        capabilities.push(CapabilityBinding {
            capability,
            declared_level: Some(1.0),
            measured_level: None,
            confidence: 0.5,
            evaluation_count: 0,
            evidence: vec![],
        });
    }
    let provider = raw
        .model
        .provider
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let model = raw
        .model
        .model
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    if provider.is_some() != model.is_some() {
        return Err(ForgeError::InvalidInput(
            "[model].provider and [model].model must be set together".into(),
        ));
    }
    let model_policy = ModelPolicy {
        strategy: raw
            .model
            .strategy
            .unwrap_or_else(|| "adaptive".into())
            .trim()
            .to_string(),
        preferred_tier: raw
            .model
            .preferred_tier
            .unwrap_or_else(|| "standard".into())
            .trim()
            .to_string(),
        allow_fallback: raw.model.allow_fallback.unwrap_or(true),
        provider,
        model,
    };
    let skills = SkillBinding {
        required: raw.skills.required.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        optional: raw.skills.optional.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
    };
    let tools = ToolRequirement {
        required: raw.tools.required.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        optional: raw.tools.optional.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
    };
    let knowledge = KnowledgeRequirement {
        sources: raw
            .knowledge
            .sources
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    };
    let context_policy = ContextPolicy {
        max_initial_tokens: raw.context.max_initial_tokens.unwrap_or(16_000),
        max_knowledge_tokens: raw.context.max_knowledge_tokens.unwrap_or(2_500),
        max_source_tokens: raw.context.max_source_tokens.unwrap_or(8_000),
    };
    let collaboration = CollaborationPolicy {
        can_delegate: raw.collaboration.can_delegate.unwrap_or(true),
        can_request_help: raw.collaboration.can_request_help.unwrap_or(true),
        can_review: raw.collaboration.can_review.unwrap_or(true),
        can_propose_contracts: raw.collaboration.can_propose_contracts.unwrap_or(true),
    };
    let evolution = EvolutionPolicy {
        collect_observations: raw.evolution.collect_observations.unwrap_or(false),
        allow_candidate_generation: raw.evolution.allow_candidate_generation.unwrap_or(false),
        automatic_promotion: raw.evolution.automatic_promotion.unwrap_or(false),
    };
    let mut revision = AgentRevision {
        agent_id: AgentId::from(agent_id),
        revision,
        identity,
        instructions,
        instructions_source: raw.instructions.source,
        capabilities,
        model_policy,
        skills,
        tools,
        knowledge,
        behavior: AgentBehavior::default(),
        collaboration,
        context_policy,
        evolution,
        content_hash: String::new(),
        created_at,
        parent_revision,
        source: source.to_string(),
    };
    revision.content_hash = compute_agent_revision_hash(&revision);
    Ok(revision)
}

fn parse_manifest_text(
    manifest_text: &str,
    _base_dir: &Path,
) -> Result<RawManifest, ForgeError> {
    toml::from_str::<RawManifest>(manifest_text)
        .map_err(|e| ForgeError::InvalidInput(format!("invalid agent manifest: {e}")))
}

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
            if self.storage.get_agent_definition(definition.id.as_str())?.is_some() {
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
                    if self.storage.get_agent_definition(definition.id.as_str())?.is_some() {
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
            (manifest_path.join("agent.toml"), manifest_path.to_path_buf())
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
            ForgeError::InvalidInput(format!("cannot read manifest {}: {e}", manifest_file.display()))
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
            .ok_or_else(|| ForgeError::InvalidInput("[agent].id is required (or pass --id)".into()))?;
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
            (manifest_path.join("agent.toml"), manifest_path.to_path_buf())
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
            ForgeError::InvalidInput(format!("cannot read manifest {}: {e}", manifest_file.display()))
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
        if let Some(manifest_id) = raw.agent.id.as_deref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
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
            return Err(ForgeError::InvalidInput(format!("agent already exists: {new_id}")));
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

    pub fn activate_revision(&self, agent_id: &str, revision: u64) -> Result<AgentDefinition, ForgeError> {
        let def = self.get_exact(agent_id)?;
        if self.storage.get_agent_revision(def.id.as_str(), revision)?.is_none() {
            return Err(ForgeError::InvalidInput(format!(
                "agent revision not found: {}@{revision}",
                def.id
            )));
        }
        let now = now_millis();
        self.storage.set_agent_active_revision(def.id.as_str(), revision, now)?;
        self.get_exact(agent_id)
    }

    pub fn archive(&self, agent_id: &str) -> Result<(), ForgeError> {
        let def = self.get_exact(agent_id)?;
        let now = now_millis();
        let changed = self
            .storage
            .set_agent_status(def.id.as_str(), AgentDefinitionStatus::Archived, now)?;
        if !changed {
            return Err(ForgeError::InvalidInput(format!("agent not found: {agent_id}")));
        }
        Ok(())
    }
}

fn manifest_warnings(revision: &AgentRevision) -> Vec<String> {
    let mut warnings = Vec::new();
    if revision.instructions.trim().is_empty() {
        warnings.push("agent has no instructions; only the system safety prompt will be used".into());
    }
    if revision.capabilities.is_empty() {
        warnings.push("agent declares no capabilities".into());
    }
    warnings
}

fn builtin_agents(now: i64) -> Vec<(AgentDefinition, AgentRevision)> {
    struct Spec {
        id: &'static str,
        name: &'static str,
        description: &'static str,
        capabilities: &'static [&'static str],
        required_skills: &'static [&'static str],
        optional_skills: &'static [&'static str],
        required_tools: &'static [&'static str],
        preferred_tier: &'static str,
        instructions: &'static str,
    }
    let specs = [
        Spec {
            id: "builtin:general",
            name: "General Engineer",
            description: "General software engineering agent for exploration, implementation and verification.",
            capabilities: &["engineering.implementation", "engineering.analysis", "engineering.testing", "language.rust", "language.typescript"],
            required_skills: &["implement-feature"],
            optional_skills: &["explore-codebase", "review-changes"],
            required_tools: &["source.context", "source.read", "source.edit", "verification.request", "result.submit"],
            preferred_tier: "standard",
            instructions: "You are Forge's general software engineer. Read before editing, stay inside the requested scope, verify your work and report what was not checked.",
        },
        Spec {
            id: "builtin:implementer",
            name: "Implementer",
            description: "Focused implementation worker for scoped engineering tasks.",
            capabilities: &["engineering.implementation", "engineering.testing"],
            required_skills: &["implement-feature"],
            optional_skills: &[],
            required_tools: &["source.context", "source.read", "source.edit", "verification.request", "result.submit"],
            preferred_tier: "standard",
            instructions: "Implement the assigned task completely inside its write scope. Use edit_file/write_file for source edits, run the smallest meaningful verification and finish with submit_result.",
        },
        Spec {
            id: "builtin:reviewer",
            name: "Reviewer",
            description: "Independent reviewer focused on correctness, scope and evidence.",
            capabilities: &["engineering.review", "engineering.verification", "analysis.risk"],
            required_skills: &["review-changes"],
            optional_skills: &[],
            required_tools: &["source.read", "source.symbols", "source.outline", "source.search"],
            preferred_tier: "strong",
            instructions: "Review changes independently against acceptance criteria. Do not edit source files. Report concrete blockers with file and line evidence, and state checks you could not perform.",
        },
        Spec {
            id: "builtin:rust-engineer",
            name: "Rust Engineer",
            description: "Rust systems engineer for core logic, performance and tests.",
            capabilities: &["language.rust", "engineering.implementation", "engineering.performance", "engineering.testing", "engineering.architecture"],
            required_skills: &["implement-feature"],
            optional_skills: &["explore-codebase"],
            required_tools: &["source.context", "source.read", "source.edit", "verification.request", "result.submit"],
            preferred_tier: "strong",
            instructions: "You are a Rust engineer. Prefer existing crate boundaries and patterns, keep changes scoped, and verify with cargo tests where available.",
        },
        Spec {
            id: "builtin:nsh-engineer",
            name: "NSH Engineer",
            description: "Cross-platform NSH application engineer for TSX, native bridges and mobile layout.",
            capabilities: &["framework.nsh", "ui.implementation", "ui.layout", "ui.reactive", "ui.canvas", "native.bridge", "platform.ios", "platform.macos", "test.headless"],
            required_skills: &["implement-feature"],
            optional_skills: &["explore-codebase", "review-changes"],
            required_tools: &["source.context", "source.read", "source.edit", "verification.request", "result.submit"],
            preferred_tier: "strong",
            instructions: "You are an NSH application engineer. Follow the project's NSH design and coding guides, keep iOS and macOS layouts compatible, and verify UI changes with the available NSH checks.",
        },
        Spec {
            id: "builtin:ui-designer",
            name: "UI Designer",
            description: "Interface designer for layout, hierarchy, accessibility and visual review.",
            capabilities: &["design.interface", "design.review", "ui.layout", "ui.accessibility", "platform.ios", "platform.macos"],
            required_skills: &[],
            optional_skills: &["review-changes"],
            required_tools: &["source.read", "source.symbols", "source.outline", "source.search"],
            preferred_tier: "strong",
            instructions: "Review and describe interface problems in concrete, implementable terms: hierarchy, spacing, states, accessibility and target-platform differences. Do not edit source files unless explicitly assigned an implementation task.",
        },
    ];
    specs
        .into_iter()
        .map(|spec| {
            let mut revision = AgentRevision {
                agent_id: AgentId::from(spec.id),
                revision: 1,
                identity: AgentIdentity {
                    name: spec.name.to_string(),
                    version: "1.0.0".into(),
                    description: spec.description.to_string(),
                    role: Some(spec.id.trim_start_matches(BUILTIN_PREFIX).to_string()),
                    avatar: None,
                },
                instructions: spec.instructions.to_string(),
                instructions_source: None,
                capabilities: spec
                    .capabilities
                    .iter()
                    .map(|c| CapabilityBinding {
                        capability: (*c).to_string(),
                        declared_level: Some(1.0),
                        measured_level: None,
                        confidence: 0.5,
                        evaluation_count: 0,
                        evidence: vec![],
                    })
                    .collect(),
                model_policy: ModelPolicy {
                    strategy: "adaptive".into(),
                    preferred_tier: spec.preferred_tier.into(),
                    allow_fallback: true,
                    provider: None,
                    model: None,
                },
                skills: SkillBinding {
                    required: spec.required_skills.iter().map(|s| s.to_string()).collect(),
                    optional: spec.optional_skills.iter().map(|s| s.to_string()).collect(),
                },
                tools: ToolRequirement {
                    required: spec.required_tools.iter().map(|s| s.to_string()).collect(),
                    optional: vec![],
                },
                knowledge: KnowledgeRequirement::default(),
                behavior: AgentBehavior::default(),
                collaboration: CollaborationPolicy::default(),
                context_policy: ContextPolicy::default(),
                evolution: EvolutionPolicy {
                    collect_observations: true,
                    allow_candidate_generation: true,
                    automatic_promotion: false,
                },
                content_hash: String::new(),
                created_at: now,
                parent_revision: None,
                source: "builtin".into(),
            };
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
            (definition, revision)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_store::Storage;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "forge-agents-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const MANIFEST: &str = r#"
[agent]
id = "nsh-engineer"
name = "NSH Engineer"
version = "1.0.0"
description = "NSH specialist"

[instructions]
source = "instructions.md"

[model]
strategy = "adaptive"
preferred_tier = "strong"
allow_fallback = true

[capabilities]
provides = ["ui.layout", "ui.reactive", "native.bridge", "platform.ios"]

[skills]
required = ["implement-feature"]
optional = ["diagnose-nsh-canvas"]

[knowledge]
sources = ["framework:nsh", "project:architecture"]

[tools]
required = ["source.context", "source.read", "source.edit", "verification.request", "result.submit"]
optional = ["codegraph.context"]

[context]
max_initial_tokens = 12000

[collaboration]
can_delegate = true

[evolution]
collect_observations = true
"#;

    #[test]
    fn creates_and_updates_versioned_agent_from_manifest() {
        let dir = temp_dir("crud");
        std::fs::write(dir.join("instructions.md"), "Follow the NSH design guides.").unwrap();
        let manifest = dir.join("agent.toml");
        std::fs::write(&manifest, MANIFEST).unwrap();
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let registry = AgentRegistry::new(storage.clone());

        let (def, rev, warnings) = registry.create_from_manifest(&manifest, "user").unwrap();
        assert_eq!(def.id.as_str(), "nsh-engineer");
        assert_eq!(rev.revision, 1);
        assert!(rev.instructions.contains("Follow the NSH design guides."));
        assert_eq!(rev.capabilities.len(), 4);
        assert_eq!(rev.context_policy.max_initial_tokens, 12000);
        assert!(!rev.content_hash.is_empty());
        assert!(warnings.is_empty());
        assert_eq!(registry.active_revision("nsh-engineer").unwrap().revision, 1);

        let resolution = resolve_agent_tools(&rev, &["read_file", "search_code", "list_files", "edit_file", "run_command", "submit_result"]);
        assert!(resolution.tools.contains(&"read_file".to_string()));
        assert!(resolution.tools.contains(&"search_code".to_string()));
        assert!(resolution.tools.contains(&"list_files".to_string()));
        assert!(resolution.tools.contains(&"run_command".to_string()));
        assert!(resolution.tools.contains(&"submit_result".to_string()));
        // codegraph.context is optional and unavailable in this build; ignored with warning
        assert!(resolution.warnings.iter().any(|w| w.contains("codegraph.context")));

        // second manifest becomes revision 2 and leaves revision 1 intact
        let updated = MANIFEST.replace("NSH specialist", "NSH specialist v2");
        let (rev2, _) = registry.update_from_toml("nsh-engineer", &updated, &dir).unwrap();
        assert_eq!(rev2.revision, 2);
        assert_eq!(rev2.parent_revision, Some(1));
        assert_eq!(registry.active_revision("nsh-engineer").unwrap().identity.description, "NSH specialist v2");
        assert_eq!(registry.revision("nsh-engineer", 1).unwrap().identity.description, "NSH specialist");
        assert_eq!(registry.revision_summaries("nsh-engineer").unwrap().len(), 2);

        let activated = registry.activate_revision("nsh-engineer", 1).unwrap();
        assert_eq!(activated.active_revision, 1);
        assert!(registry.activate_revision("nsh-engineer", 99).is_err());

        let copy = registry.duplicate("nsh-engineer", "nsh-engineer-copy", None).unwrap();
        assert_eq!(copy.name, "NSH Engineer Copy");
        assert_eq!(registry.active_revision("nsh-engineer-copy").unwrap().revision, 1);

        registry.archive("nsh-engineer-copy").unwrap();
        assert!(registry.list(false).unwrap().iter().all(|a| a.id.as_str() != "nsh-engineer-copy"));
        assert_eq!(registry.list(true).unwrap().iter().filter(|a| a.id.as_str() == "nsh-engineer-copy").count(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_escape_instruction_paths_and_duplicate_ids() {
        let dir = temp_dir("safety");
        let outside = dir.parent().unwrap().join(format!("outside-{}.md", uuid::Uuid::new_v4()));
        std::fs::write(&outside, "secret").unwrap();
        let escaping = MANIFEST.replace("source = \"instructions.md\"", "source = \"../outside.md\"");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let registry = AgentRegistry::new(storage);
        let err = registry.create_from_toml(&escaping, &dir, None, "user").unwrap_err();
        assert!(err.to_string().contains("instructions source") || err.to_string().contains("manifest directory"));
        let _ = std::fs::remove_file(&outside);

        std::fs::write(dir.join("instructions.md"), "ok").unwrap();
        registry.create_from_toml(MANIFEST, &dir, None, "user").unwrap();
        let duplicate = registry.create_from_toml(MANIFEST, &dir, None, "user").unwrap_err();
        assert!(duplicate.to_string().contains("already exists"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn seeds_builtin_agents_idempotently_and_resolves_short_alias() {
        let dir = temp_dir("builtins");
        let storage = Arc::new(Storage::open(dir.join("forge.db")).unwrap());
        let registry = AgentRegistry::new(storage);
        assert_eq!(registry.ensure_builtins().unwrap(), 6);
        assert_eq!(registry.ensure_builtins().unwrap(), 0);
        let rust = registry.get("rust-engineer").unwrap();
        assert_eq!(rust.id.as_str(), "builtin:rust-engineer");
        assert_eq!(registry.list(false).unwrap().len(), 6);
        let rev = registry.active_revision("nsh-engineer").unwrap();
        assert!(rev.capabilities.iter().any(|c| c.capability == "ui.layout"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
