use super::*;

pub(crate) fn validate_agent_id(id: &str) -> Result<(), ForgeError> {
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

pub(crate) fn read_instruction_source(base_dir: &Path, source: &str) -> Result<String, ForgeError> {
    let rel = Path::new(source);
    if rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(ForgeError::InvalidInput(format!(
            "instructions source must be a relative path inside the manifest directory: {source}"
        )));
    }
    let base_canonical = base_dir.canonicalize().map_err(|e| {
        ForgeError::InvalidInput(format!("manifest directory {}: {e}", base_dir.display()))
    })?;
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
pub(crate) struct RawManifest {
    pub(crate) agent: RawAgentSection,
    #[serde(default)]
    pub(crate) instructions: RawInstructions,
    #[serde(default)]
    pub(crate) model: RawModel,
    #[serde(default)]
    pub(crate) capabilities: RawCapabilities,
    #[serde(default)]
    pub(crate) skills: RawSkills,
    #[serde(default)]
    pub(crate) knowledge: RawKnowledge,
    #[serde(default)]
    pub(crate) tools: RawTools,
    #[serde(default)]
    pub(crate) context: RawContext,
    #[serde(default)]
    pub(crate) collaboration: RawCollaboration,
    #[serde(default)]
    pub(crate) evolution: RawEvolution,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawAgentSection {
    #[serde(default)]
    pub(crate) id: Option<String>,
    #[serde(default)]
    pub(crate) name: Option<String>,
    #[serde(default)]
    pub(crate) version: Option<String>,
    #[serde(default)]
    pub(crate) description: Option<String>,
    #[serde(default)]
    pub(crate) role: Option<String>,
    #[serde(default)]
    pub(crate) avatar: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawInstructions {
    #[serde(default)]
    pub(crate) source: Option<String>,
    #[serde(default)]
    pub(crate) text: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawModel {
    #[serde(default)]
    pub(crate) strategy: Option<String>,
    #[serde(default)]
    pub(crate) preferred_tier: Option<String>,
    #[serde(default)]
    pub(crate) allow_fallback: Option<bool>,
    #[serde(default)]
    pub(crate) provider: Option<String>,
    #[serde(default)]
    pub(crate) model: Option<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawCapabilities {
    #[serde(default)]
    pub(crate) provides: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawSkills {
    #[serde(default)]
    pub(crate) required: Vec<String>,
    #[serde(default)]
    pub(crate) optional: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawTools {
    #[serde(default)]
    pub(crate) required: Vec<String>,
    #[serde(default)]
    pub(crate) optional: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawKnowledge {
    #[serde(default)]
    pub(crate) sources: Vec<String>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawContext {
    #[serde(default)]
    pub(crate) max_initial_tokens: Option<usize>,
    #[serde(default)]
    pub(crate) max_knowledge_tokens: Option<usize>,
    #[serde(default)]
    pub(crate) max_source_tokens: Option<usize>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawCollaboration {
    #[serde(default)]
    pub(crate) can_delegate: Option<bool>,
    #[serde(default)]
    pub(crate) can_request_help: Option<bool>,
    #[serde(default)]
    pub(crate) can_review: Option<bool>,
    #[serde(default)]
    pub(crate) can_propose_contracts: Option<bool>,
}

#[derive(Debug, Deserialize, Default)]
pub(crate) struct RawEvolution {
    #[serde(default)]
    pub(crate) collect_observations: Option<bool>,
    #[serde(default)]
    pub(crate) allow_candidate_generation: Option<bool>,
    #[serde(default)]
    pub(crate) automatic_promotion: Option<bool>,
}

pub(crate) fn build_revision(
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
        role: raw
            .agent
            .role
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty()),
        avatar: raw
            .agent
            .avatar
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty()),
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
        required: raw
            .skills
            .required
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        optional: raw
            .skills
            .optional
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    };
    let tools = ToolRequirement {
        required: raw
            .tools
            .required
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        optional: raw
            .tools
            .optional
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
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
    let mut revision = AgentRevision { role_write: None, output_kind: None, thinking_level: None,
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

pub(crate) fn parse_manifest_text(manifest_text: &str, _base_dir: &Path) -> Result<RawManifest, ForgeError> {
    toml::from_str::<RawManifest>(manifest_text)
        .map_err(|e| ForgeError::InvalidInput(format!("invalid agent manifest: {e}")))
}

pub(crate) fn manifest_warnings(revision: &AgentRevision) -> Vec<String> {
    let mut warnings = Vec::new();
    if revision.instructions.trim().is_empty() {
        warnings
            .push("agent has no instructions; only the system safety prompt will be used".into());
    }
    if revision.capabilities.is_empty() {
        warnings.push("agent declares no capabilities".into());
    }
    warnings
}

pub(crate) fn builtin_agents(now: i64) -> Vec<(AgentDefinition, AgentRevision)> {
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
            let mut revision = AgentRevision { role_write: None, output_kind: None, thinking_level: None,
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
