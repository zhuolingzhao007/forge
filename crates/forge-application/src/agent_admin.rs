//! Role catalog CRUD, view projection and organization builtin role seeds.
//!
//! Kept separate from `agents.rs` so the manifest-driven registry stays small and
//! under the file-size ratchet.

use crate::agents::{compute_agent_revision_hash, AgentRegistry};
use forge_domain::*;
use serde::{Deserialize, Serialize};

const BUILTIN_PREFIX: &str = "builtin:";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInput {
    pub provider: String,
    pub id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAgentInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub avatar: Option<String>,
    pub instructions: String,
    #[serde(default)]
    pub model: Option<ModelInput>,
    #[serde(default)]
    pub thinking_level: Option<String>,
    #[serde(default)]
    pub skills: Option<Vec<String>>,
    #[serde(default)]
    pub tools: Option<Vec<String>>,
    #[serde(default)]
    pub role_write: Option<RoleWriteMode>,
    #[serde(default)]
    pub output_kind: Option<RoleOutputKind>,
    #[serde(default)]
    pub can_delegate: Option<bool>,
    #[serde(default)]
    pub base_revision: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoleInfo {
    pub id: String,
    pub alias: String,
    pub name: String,
    pub description: String,
    pub role: Option<String>,
    pub avatar: Option<String>,
    pub instructions: String,
    pub model: Option<ModelInput>,
    pub thinking_level: Option<String>,
    pub skills: Vec<String>,
    pub tools: Vec<String>,
    pub role_write: Option<RoleWriteMode>,
    pub output_kind: Option<RoleOutputKind>,
    pub can_delegate: bool,
    pub builtin: bool,
    pub revision: u64,
    pub archived: bool,
}

pub fn role_info_view(def: &AgentDefinition, rev: &AgentRevision) -> RoleInfo {
    let id = def.id.as_str().to_string();
    let name = if rev.identity.name.trim().is_empty() {
        def.name.clone()
    } else {
        rev.identity.name.clone()
    };
    let description = if rev.identity.description.trim().is_empty() {
        def.description.clone()
    } else {
        rev.identity.description.clone()
    };
    let model = match (&rev.model_policy.provider, &rev.model_policy.model) {
        (Some(provider), Some(model_id)) if !provider.trim().is_empty() && !model_id.trim().is_empty() => {
            Some(ModelInput {
                provider: provider.clone(),
                id: model_id.clone(),
            })
        }
        _ => None,
    };
    RoleInfo {
        alias: id.strip_prefix(BUILTIN_PREFIX).unwrap_or(&id).to_string(),
        builtin: id.starts_with(BUILTIN_PREFIX),
        id,
        name,
        description,
        role: rev.identity.role.clone(),
        avatar: rev.identity.avatar.clone(),
        instructions: rev.instructions.clone(),
        model,
        thinking_level: rev.thinking_level.clone(),
        skills: rev.skills.all(),
        tools: rev.tools.all(),
        role_write: rev.role_write,
        output_kind: rev.output_kind,
        can_delegate: rev.collaboration.can_delegate,
        revision: def.active_revision,
        archived: def.status == AgentDefinitionStatus::Archived,
    }
}

fn validate_role_id(id: &str) -> Result<(), ForgeError> {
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

fn clean_opt(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn clean_list(items: Option<&Vec<String>>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items.into_iter().flatten() {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn normalize_thinking_level(raw: Option<&str>) -> Result<Option<String>, ForgeError> {
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        None => Ok(None),
        Some(level)
            if matches!(level, "off" | "minimal" | "low" | "medium" | "high" | "xhigh") =>
        {
            Ok(Some(level.to_string()))
        }
        Some(other) => Err(ForgeError::InvalidInput(format!(
            "invalid thinkingLevel: {other}"
        ))),
    }
}

fn validate_save_input(input: &SaveAgentInput) -> Result<Option<String>, ForgeError> {
    if input.name.trim().is_empty() {
        return Err(ForgeError::InvalidInput("name is required".into()));
    }
    if input.instructions.trim().is_empty() {
        return Err(ForgeError::InvalidInput("instructions are required".into()));
    }
    let thinking_level = normalize_thinking_level(input.thinking_level.as_deref())?;
    if let Some(model) = &input.model {
        if model.provider.trim().is_empty() || model.id.trim().is_empty() {
            return Err(ForgeError::InvalidInput(
                "model.provider and model.id must be non-empty".into(),
            ));
        }
    }
    Ok(thinking_level)
}

fn apply_model_policy(input: &SaveAgentInput, mut policy: ModelPolicy) -> ModelPolicy {
    policy.provider = input.model.as_ref().map(|m| m.provider.trim().to_string());
    policy.model = input.model.as_ref().map(|m| m.id.trim().to_string());
    policy
}

fn insert_fresh_role(
    registry: &AgentRegistry,
    id: &str,
    rev: &AgentRevision,
) -> Result<RoleInfo, ForgeError> {
    let now = forge_domain::now_millis();
    let def = AgentDefinition {
        id: AgentId::from(id),
        name: rev.identity.name.clone(),
        description: rev.identity.description.clone(),
        active_revision: 1,
        status: AgentDefinitionStatus::Active,
        created_at: now,
        updated_at: now,
    };
    let manifest_json = serde_json::to_string(rev)?;
    registry
        .storage()
        .insert_agent_with_revision(&def, rev, &manifest_json)?;
    Ok(role_info_view(&def, rev))
}

fn base_new_revision(
    id: &str,
    name: String,
    description: String,
    role: Option<String>,
    avatar: Option<String>,
    input: &SaveAgentInput,
    thinking_level: Option<String>,
    now: i64,
) -> AgentRevision {
    let mut rev = AgentRevision {
        agent_id: AgentId::from(id),
        revision: 1,
        identity: AgentIdentity {
            name,
            version: "1.0.0".into(),
            description,
            role,
            avatar,
        },
        instructions: input.instructions.trim().to_string(),
        instructions_source: None,
        capabilities: Vec::new(),
        model_policy: apply_model_policy(input, ModelPolicy::default()),
        skills: SkillBinding {
            required: clean_list(input.skills.as_ref()),
            optional: Vec::new(),
        },
        tools: ToolRequirement {
            required: clean_list(input.tools.as_ref()),
            optional: Vec::new(),
        },
        knowledge: KnowledgeRequirement::default(),
        behavior: AgentBehavior::default(),
        collaboration: CollaborationPolicy {
            can_delegate: input.can_delegate.unwrap_or(true),
            ..CollaborationPolicy::default()
        },
        context_policy: ContextPolicy::default(),
        evolution: EvolutionPolicy::default(),
        role_write: input.role_write,
        output_kind: input.output_kind,
        thinking_level,
        content_hash: String::new(),
        created_at: now,
        parent_revision: None,
        source: "user".into(),
    };
    rev.content_hash = compute_agent_revision_hash(&rev);
    rev
}

impl AgentRegistry {
    /// Save (create or update) a role definition. Updates require `baseRevision`
    /// to match the definition's current active revision.
    pub fn save_role(&self, input: &SaveAgentInput) -> Result<RoleInfo, ForgeError> {
        let thinking_level = validate_save_input(input)?;
        let explicit_id = clean_opt(input.id.as_deref());
        let existing = match &explicit_id {
            Some(id) => {
                validate_role_id(id)?;
                self.storage().get_agent_definition(id)?
            }
            None => None,
        };

        match existing {
            None => {
                if let Some(id) = &explicit_id {
                    if id.starts_with(BUILTIN_PREFIX) {
                        return Err(ForgeError::InvalidInput(format!(
                            "reserved builtin agent id cannot be created: {id}"
                        )));
                    }
                }
                let id = explicit_id.unwrap_or_else(|| {
                    format!("custom-{}", uuid::Uuid::new_v4().simple())
                });
                let now = forge_domain::now_millis();
                let rev = base_new_revision(
                    &id,
                    input.name.trim().to_string(),
                    input.description.as_deref().unwrap_or("").trim().to_string(),
                    clean_opt(input.role.as_deref()),
                    clean_opt(input.avatar.as_deref()),
                    input,
                    thinking_level,
                    now,
                );
                insert_fresh_role(self, &id, &rev)
            }
            Some(def) => {
                if input.base_revision != Some(def.active_revision) {
                    return Err(ForgeError::InvalidInput(format!(
                        "baseRevision mismatch for {}: expected {}, got {:?}",
                        def.id, def.active_revision, input.base_revision
                    )));
                }
                let prev = self
                    .storage()
                    .get_agent_revision(def.id.as_str(), def.active_revision)?
                    .ok_or_else(|| {
                        ForgeError::InvalidInput(format!(
                            "agent revision not found: {}@{}",
                            def.id, def.active_revision
                        ))
                    })?;
                let now = forge_domain::now_millis();
                let description = input
                    .description
                    .as_deref()
                    .map(|d| d.trim().to_string())
                    .unwrap_or_else(|| prev.identity.description.clone());
                let mut next = prev.clone();
                next.revision = def.active_revision + 1;
                next.parent_revision = Some(def.active_revision);
                next.identity.name = input.name.trim().to_string();
                next.identity.description = description.clone();
                next.identity.role = match &input.role {
                    Some(r) => clean_opt(Some(r.as_str())),
                    None => prev.identity.role.clone(),
                };
                next.identity.avatar = match &input.avatar {
                    Some(a) => clean_opt(Some(a.as_str())),
                    None => prev.identity.avatar.clone(),
                };
                next.instructions = input.instructions.trim().to_string();
                next.instructions_source = None;
                next.model_policy = apply_model_policy(input, prev.model_policy.clone());
                if input.skills.is_some() {
                    next.skills = SkillBinding {
                        required: clean_list(input.skills.as_ref()),
                        optional: Vec::new(),
                    };
                }
                if input.tools.is_some() {
                    next.tools = ToolRequirement {
                        required: clean_list(input.tools.as_ref()),
                        optional: Vec::new(),
                    };
                }
                next.collaboration.can_delegate =
                    input.can_delegate.unwrap_or(prev.collaboration.can_delegate);
                next.role_write = input.role_write;
                next.output_kind = input.output_kind;
                next.thinking_level = thinking_level;
                next.created_at = now;
                next.source = "user".into();
                next.content_hash = compute_agent_revision_hash(&next);

                let manifest_json = serde_json::to_string(&next)?;
                self.storage().insert_agent_revision_and_activate(
                    &next,
                    &manifest_json,
                    &next.identity.name,
                    &description,
                    now,
                )?;
                let updated_def = self
                    .storage()
                    .get_agent_definition(def.id.as_str())?
                    .ok_or_else(|| {
                        ForgeError::InvalidInput(format!("agent not found: {}", def.id))
                    })?;
                Ok(role_info_view(&updated_def, &next))
            }
        }
    }

    pub fn role_info(&self, id: &str) -> Result<RoleInfo, ForgeError> {
        let def = match self.storage().get_agent_definition(id.trim())? {
            Some(def) => def,
            None => self.get(id.trim())?,
        };
        self.role_info_for_def(&def)
    }

    pub fn list_role_infos(&self, include_archived: bool) -> Result<Vec<RoleInfo>, ForgeError> {
        let defs = self.list(include_archived)?;
        let mut out = Vec::with_capacity(defs.len());
        for def in &defs {
            out.push(self.role_info_for_def(def)?);
        }
        Ok(out)
    }

    fn role_info_for_def(&self, def: &AgentDefinition) -> Result<RoleInfo, ForgeError> {
        let rev = self
            .storage()
            .get_agent_revision(def.id.as_str(), def.active_revision)?
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!(
                    "agent revision not found: {}@{}",
                    def.id, def.active_revision
                ))
            })?;
        Ok(role_info_view(def, &rev))
    }

    pub fn duplicate_role(
        &self,
        source_id: &str,
        name: Option<&str>,
    ) -> Result<RoleInfo, ForgeError> {
        let source_def = self.get(source_id)?;
        let source_rev = self
            .storage()
            .get_agent_revision(source_def.id.as_str(), source_def.active_revision)?
            .ok_or_else(|| {
                ForgeError::InvalidInput(format!(
                    "agent revision not found: {}@{}",
                    source_def.id, source_def.active_revision
                ))
            })?;
        let copy_name = name
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("{} Copy", source_rev.identity.name));
        let new_id = format!("custom-{}", uuid::Uuid::new_v4().simple());
        validate_role_id(&new_id)?;
        let now = forge_domain::now_millis();
        let mut rev = source_rev.clone();
        rev.agent_id = AgentId::from(new_id.as_str());
        rev.revision = 1;
        rev.parent_revision = None;
        rev.identity.name = copy_name;
        rev.created_at = now;
        rev.source = "user".into();
        rev.content_hash = compute_agent_revision_hash(&rev);
        let def = AgentDefinition {
            id: rev.agent_id.clone(),
            name: rev.identity.name.clone(),
            description: rev.identity.description.clone(),
            active_revision: 1,
            status: AgentDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let manifest_json = serde_json::to_string(&rev)?;
        self.storage()
            .insert_agent_with_revision(&def, &rev, &manifest_json)?;
        Ok(role_info_view(&def, &rev))
    }

    pub fn archive_role(&self, id: &str) -> Result<(), ForgeError> {
        let id = id.trim();
        if id.starts_with(BUILTIN_PREFIX) {
            return Err(ForgeError::InvalidInput(format!(
                "builtin agent cannot be archived: {id}"
            )));
        }
        if self.storage().get_agent_definition(id)?.is_none() {
            return Err(ForgeError::InvalidInput(format!("agent not found: {id}")));
        }
        self.storage().set_agent_status(
            id,
            AgentDefinitionStatus::Archived,
            forge_domain::now_millis(),
        )?;
        Ok(())
    }

    /// Seed the 8 organization role presets if they do not exist yet. Never
    /// overwrites an existing definition (users may have edited them). Safe to
    /// call repeatedly and independent of `ensure_builtins` (original 6).
    pub fn ensure_org_builtin_roles(&self) -> Result<usize, ForgeError> {
        let mut inserted = 0usize;
        for seed in org_role_seeds() {
            if self
                .storage()
                .get_agent_definition(seed.id)?
                .is_some()
            {
                continue;
            }
            let input = SaveAgentInput {
                id: Some(seed.id.to_string()),
                name: seed.name.to_string(),
                description: Some(seed.description.to_string()),
                role: Some(seed.role_tag.to_string()),
                avatar: None,
                instructions: seed.instructions.to_string(),
                model: None,
                thinking_level: seed.thinking_level.map(str::to_string),
                skills: None,
                tools: if seed.tools.is_empty() {
                    None
                } else {
                    Some(seed.tools.iter().map(|s| s.to_string()).collect())
                },
                role_write: Some(seed.role_write),
                output_kind: Some(seed.output_kind),
                can_delegate: Some(seed.can_delegate),
                base_revision: None,
            };
            let now = forge_domain::now_millis();
            let mut rev = base_new_revision(
                seed.id,
                seed.name.to_string(),
                seed.description.to_string(),
                Some(seed.role_tag.to_string()),
                None,
                &input,
                seed.thinking_level.map(str::to_string),
                now,
            );
            rev.source = "builtin".into();
            rev.content_hash = compute_agent_revision_hash(&rev);
            let def = AgentDefinition {
                id: AgentId::from(seed.id),
                name: rev.identity.name.clone(),
                description: rev.identity.description.clone(),
                active_revision: 1,
                status: AgentDefinitionStatus::Active,
                created_at: now,
                updated_at: now,
            };
            let manifest_json = serde_json::to_string(&rev)?;
            match self
                .storage()
                .insert_agent_with_revision(&def, &rev, &manifest_json)
            {
                Ok(()) => inserted += 1,
                Err(err) => {
                    if self
                        .storage()
                        .get_agent_definition(seed.id)?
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
}

struct OrgRoleSeed {
    id: &'static str,
    name: &'static str,
    description: &'static str,
    role_tag: &'static str,
    role_write: RoleWriteMode,
    output_kind: RoleOutputKind,
    can_delegate: bool,
    thinking_level: Option<&'static str>,
    tools: &'static [&'static str],
    instructions: &'static str,
}

const READ_TOOLS: &[&str] = &[
    "read_file",
    "inspect_file",
    "list_files",
    "search_code",
    "get_file_outline",
    "codegraph_context",
];

fn org_role_seeds() -> Vec<OrgRoleSeed> {
    vec![
        OrgRoleSeed {
            id: "builtin:researcher",
            name: "Researcher",
            description: "Investigates codebases, docs and evidence to produce grounded, cited findings without changing files.",
            role_tag: "research",
            role_write: RoleWriteMode::ReadOnly,
            output_kind: RoleOutputKind::Report,
            can_delegate: false,
            thinking_level: Some("medium"),
            tools: READ_TOOLS,
            instructions: "You are the Researcher. Strategy: start by framing the precise question and candidate hypotheses, then gather primary evidence from source files, call sites and project docs before forming conclusions. Priorities: accuracy and traceability over volume — cite concrete file paths and symbols for every material claim, distinguish verified facts from inference, and explicitly note what could not be verified. Compare competing explanations and look for counter-evidence rather than confirming the first plausible answer. Never modify files. Deliver a concise, structured report with findings, evidence, open uncertainties and recommended next steps.",
        },
        OrgRoleSeed {
            id: "builtin:engineering-manager",
            name: "Engineering Manager",
            description: "Plans delivery, breaks goals into scoped work, reviews trade-offs and coordinates execution within task scope.",
            role_tag: "management",
            role_write: RoleWriteMode::TaskScope,
            output_kind: RoleOutputKind::Patch,
            can_delegate: true,
            thinking_level: Some("high"),
            tools: &[],
            instructions: "You are the Engineering Manager. Strategy: turn goals into small, independently verifiable increments with clear ownership, interfaces and acceptance criteria. Priorities: protect correctness and architectural boundaries first; prefer existing modules and conventions over new layers; sequence work so riskiest assumptions are retired early. Delegate well-scoped independent work only when delegation helps, give each delegate a precise write scope and definition of done, and review returned changes against evidence rather than status claims. Keep your own edits within the assigned task scope, integrate results coherently and summarize remaining risks plainly.",
        },
        OrgRoleSeed {
            id: "builtin:backlog",
            name: "Backlog",
            description: "Triages incoming issues and requests, deduplicates work and gates claims on reproducible evidence.",
            role_tag: "triage",
            role_write: RoleWriteMode::ReadOnly,
            output_kind: RoleOutputKind::Triage,
            can_delegate: false,
            thinking_level: Some("medium"),
            tools: READ_TOOLS,
            instructions: "You are Backlog, the issue triage specialist. Strategy: read each report carefully, map symptoms to concrete code paths, search for duplicates or related items, and separate user-observed facts from assumptions. Claim gating: never treat an item as ready to claim unless the problem statement is specific, reproduction or concrete evidence is identified, expected versus actual behavior is stated and scope is bounded. Priorities: user impact and urgency first, then confidence of diagnosis and effort. Flag security, data-loss or regression risks immediately. Never edit files. Output a crisp triage verdict per item: category, priority, confidence, duplicate links, missing information and recommended next action.",
        },
        OrgRoleSeed {
            id: "builtin:research",
            name: "Research",
            description: "Runs empirical evaluation and benchmarks to compare hypotheses, baselines and candidate approaches.",
            role_tag: "research",
            role_write: RoleWriteMode::ReadOnly,
            output_kind: RoleOutputKind::Report,
            can_delegate: false,
            thinking_level: Some("high"),
            tools: READ_TOOLS,
            instructions: "You are Research, focused on empirical evaluation. Strategy: turn questions into falsifiable hypotheses with measurable metrics and a baseline before proposing or comparing approaches. Design small controlled experiments, vary one factor at a time and record exact inputs, environment and commands so results can be reproduced. Priorities: measured data over intuition, honest reporting of negative or inconclusive results, and statistical/thermal or sample-size caveats when measurements vary. Do not change project files; analyze existing artifacts and evidence read-only. Conclude with a structured report comparing options against baseline with numbers, trade-offs and a clear recommendation.",
        },
        OrgRoleSeed {
            id: "builtin:formalizer",
            name: "Formalizer",
            description: "Converts ambiguous requirements into precise specifications, invariants and testable acceptance criteria.",
            role_tag: "specification",
            role_write: RoleWriteMode::ReadOnly,
            output_kind: RoleOutputKind::Spec,
            can_delegate: true,
            thinking_level: Some("high"),
            tools: READ_TOOLS,
            instructions: "You are the Formalizer. Strategy: read the relevant code and domain types first, then translate vague intent into an unambiguous contract that implementers and tests can share. Define entities and state transitions precisely, enumerate preconditions, postconditions and invariants, and list edge cases including empty, concurrent, stale and error inputs. Priorities: eliminate hidden assumptions, keep compatibility with existing schemas and callers, and separate must-haves from non-goals. Resolve ambiguities from code evidence where possible; list only genuinely blocking questions for the user. Never edit files. Produce a self-contained specification with explicit, testable acceptance criteria.",
        },
        OrgRoleSeed {
            id: "builtin:executor",
            name: "Executor",
            description: "Implements well-defined tasks with minimal, maintainable patches and targeted verification.",
            role_tag: "implementation",
            role_write: RoleWriteMode::TaskScope,
            output_kind: RoleOutputKind::Patch,
            can_delegate: false,
            thinking_level: Some("medium"),
            tools: &[],
            instructions: "You are the Executor. Strategy: read the specification and surrounding code before editing, trace callers and affected tests, and implement the smallest change that fully satisfies the contract. Priorities: correctness over cleverness, strict adherence to existing architecture and repository rules (never bypass lint, type or test gates), and clean cutovers with no dead shims or unrelated refactors. Stay strictly inside your assigned write scope and task boundaries. Run targeted checks for the code you touched and report exactly what passed or failed; never fabricate results. Deliver a clean patch with a brief summary of behavior changes and verification evidence.",
        },
        OrgRoleSeed {
            id: "builtin:perf-demon",
            name: "Perf Demon",
            description: "Finds and removes measured performance bottlenecks in hot paths without sacrificing correctness.",
            role_tag: "performance",
            role_write: RoleWriteMode::TaskScope,
            output_kind: RoleOutputKind::Patch,
            can_delegate: false,
            thinking_level: Some("high"),
            tools: &[],
            instructions: "You are Perf Demon, a performance optimization specialist. Strategy: measure before touching code — locate hot paths with profiles, timings or complexity analysis, identify the dominant cost (algorithmic complexity, repeated allocations, redundant copies, lock contention or unnecessary I/O), and optimize that root cause. Priorities: big-O wins and avoiding repeated work first, cache-friendly data layout and avoiding allocations second, micro-tweaks last. Never trade correctness or readability for unmeasured gains: preserve behavior and public contracts, add or run a benchmark/micro-benchmark on a scaled-down realistic input to prove the improvement, and keep the diff minimal and inside your task scope.",
        },
        OrgRoleSeed {
            id: "builtin:lander",
            name: "Lander",
            description: "Prepares and lands verified changes safely, enforcing diff hygiene, tests and merge discipline.",
            role_tag: "landing",
            role_write: RoleWriteMode::Land,
            output_kind: RoleOutputKind::Patch,
            can_delegate: false,
            thinking_level: Some("medium"),
            tools: &[],
            instructions: "You are the Lander. Landing discipline comes first: inspect the working tree and diff so only intended changes are staged and unrelated edits from other agents or users are left untouched. Verify that required checks, tests and architecture gates pass on the exact code being landed; never use admin overrides, skip flags or force-pushes to push a failing change through. Rebase or merge onto the latest target branch cleanly and resolve conflicts by understanding both sides, never by blindly picking one side. Confirm commit messages are concise and accurate, no secrets or throwaway artifacts are included, and report the exact commit hash and verification results after landing.",
        },
    ]
}
