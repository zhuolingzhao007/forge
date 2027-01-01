//! Org-aware team template application service: slot graph validation,
//! optimistic-concurrency saves, deep-copy duplicate, archive rules, and
//! pinned org policy snapshots for Mission creation.

use crate::agents::AgentRegistry;
use crate::org_seed;
use crate::org_view;
use crate::teams::{compute_team_revision_hash, TeamService};
use forge_domain::org::{OrgEdge, OrgEdgeKind, SlotOverrides};
use forge_domain::*;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

pub const BUILTIN_ORG_TEAM_ID: &str = "builtin:engineering-org";

static NEXT_ORG_ID: AtomicU64 = AtomicU64::new(1);

/// Stable dedup key for a team member: explicit non-blank slot id wins, else agent id.
pub fn member_slot_key(slot_id: Option<&str>, agent_id: &str) -> String {
    slot_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(agent_id)
        .to_string()
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgSlotInput {
    pub slot_id: String,
    pub agent_id: String,
    #[serde(default)]
    pub parent_slot: Option<String>,
    #[serde(default)]
    pub responsibility: Option<String>,
    #[serde(default = "default_required")]
    pub required: bool,
    #[serde(default)]
    pub max_swarm: Option<u32>,
    #[serde(default)]
    pub overrides: Option<SlotOverrides>,
}

fn default_required() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOrgTeamInput {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub base_revision: Option<u64>,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub approver_title: Option<String>,
    #[serde(default)]
    pub coordination: Option<String>,
    #[serde(default)]
    pub max_active_agents: Option<u64>,
    #[serde(default)]
    pub allow_temporary_agents: Option<bool>,
    #[serde(default)]
    pub slots: Vec<OrgSlotInput>,
    #[serde(default)]
    pub edges: Vec<OrgEdge>,
    #[serde(default)]
    pub landing: Option<crate::org_snapshot::OrgLandingInput>,
    #[serde(default)]
    pub claim_gate: Option<bool>,
}

pub(crate) struct ValidatedOrg {
    pub name: String,
    pub description: String,
    pub approver_title: Option<String>,
    pub coordination: CoordinationMode,
    pub max_active_agents: u32,
    pub allow_temporary_agents: bool,
    pub members: Vec<TeamMemberDefinition>,
    pub edges: Vec<OrgEdge>,
}

fn invalid(msg: impl Into<String>) -> ForgeError {
    ForgeError::InvalidInput(msg.into())
}

pub(crate) fn validate_org_team_id(id: &str) -> Result<(), ForgeError> {
    if id.is_empty() || id.len() > 128 {
        return Err(invalid("team id must be 1-128 characters"));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(invalid(format!(
            "team id '{id}' may only contain letters, digits, '.', '_', '-' and ':'"
        )));
    }
    Ok(())
}

fn fresh_custom_team_id() -> String {
    let n = NEXT_ORG_ID.fetch_add(1, Ordering::Relaxed);
    format!("org-team-{:x}-{:x}", now_millis(), n)
}

fn opt_trim(s: Option<&str>) -> Option<String> {
    s.map(str::trim)
        .filter(|t| !t.is_empty())
        .map(str::to_string)
}

/// Pure validation of slot graph, role references, edge rules and policy caps.
/// Storage lookups are only read-only role registry checks.
pub(crate) fn validate_org_input(
    input: &SaveOrgTeamInput,
    existing: Option<&TeamRevision>,
    registry: &AgentRegistry,
) -> Result<ValidatedOrg, ForgeError> {
    let name = input.name.trim().to_string();
    if name.is_empty() {
        return Err(invalid("team name is required"));
    }
    if input.slots.is_empty() {
        return Err(invalid("org team must have at least one slot"));
    }
    let max_active = match input.max_active_agents {
        Some(n) if n >= 1 && n <= u32::MAX as u64 => n as u32,
        Some(_) => return Err(invalid("maxActiveAgents must be >= 1")),
        None => existing
            .map(|r| r.membership_policy.max_active_agents)
            .unwrap_or(4),
    };
    let coordination = match &input.coordination {
        Some(s) => CoordinationMode::parse(s)
            .ok_or_else(|| invalid(format!("invalid coordination mode: {s}")))?,
        None => existing
            .map(|r| r.coordination)
            .unwrap_or(CoordinationMode::LeadWorker),
    };

    let mut slot_ids: HashSet<String> = HashSet::new();
    let mut raw_parents: HashMap<String, Option<String>> = HashMap::new();
    let mut members = Vec::with_capacity(input.slots.len());
    for slot in &input.slots {
        let sid = slot.slot_id.trim();
        if sid.is_empty() {
            return Err(invalid("slotId must not be empty"));
        }
        if !slot_ids.insert(sid.to_string()) {
            return Err(invalid(format!("duplicate slotId: {sid}")));
        }
        if matches!(slot.max_swarm, Some(0)) {
            return Err(invalid(format!("slot {sid} maxSwarm must be >= 1")));
        }
        let agent = registry.get(slot.agent_id.trim())?;
        if agent.status == AgentDefinitionStatus::Archived {
            return Err(invalid(format!("slot {sid} agent is archived: {}", agent.id)));
        }
        let parent = opt_trim(slot.parent_slot.as_deref());
        raw_parents.insert(sid.to_string(), parent.clone());
        members.push(TeamMemberDefinition {
            agent_id: agent.id.clone(),
            revision: None,
            responsibility: opt_trim(slot.responsibility.as_deref()),
            required: slot.required,
            slot_id: Some(sid.to_string()),
            parent_slot: parent,
            max_swarm: slot.max_swarm,
            overrides: slot.overrides.clone(),
        });
    }

    for sid in &slot_ids {
        let mut cur = raw_parents.get(sid).and_then(|p| p.as_deref());
        let mut steps = 0usize;
        while let Some(p) = cur {
            if p == sid || steps >= input.slots.len() {
                return Err(invalid(format!("parentSlot cycle or self reference at {sid}")));
            }
            if !slot_ids.contains(p) {
                return Err(invalid(format!("slot {sid} has unknown parentSlot {p}")));
            }
            steps += 1;
            cur = raw_parents.get(p).and_then(|p| p.as_deref());
        }
    }

    for edge in &input.edges {
        let from = edge.from_slot.trim();
        let to = edge.to_slot.trim();
        if !slot_ids.contains(from) {
            return Err(invalid(format!("edge fromSlot is not a slot: {from}")));
        }
        if edge.kind == OrgEdgeKind::Land {
            if to != "main" {
                return Err(invalid("land edge toSlot must be \"main\""));
            }
        } else {
            if !slot_ids.contains(to) {
                return Err(invalid(format!("edge toSlot is not a slot: {to}")));
            }
            if to == from {
                return Err(invalid("non-land edge cannot target its own fromSlot"));
            }
        }
    }

    Ok(ValidatedOrg {
        name,
        description: match &input.description {
            Some(d) => d.trim().to_string(),
            None => existing
                .map(|r| r.identity.description.clone())
                .unwrap_or_default(),
        },
        approver_title: opt_trim(input.approver_title.as_deref()),
        coordination,
        max_active_agents: max_active,
        allow_temporary_agents: input.allow_temporary_agents.unwrap_or_else(|| {
            existing
                .map(|r| r.membership_policy.allow_temporary_agents)
                .unwrap_or(false)
        }),
        members,
        edges: input.edges.clone(),
    })
}

fn build_revision(
    team_id: &TeamId,
    revision_num: u64,
    v: ValidatedOrg,
    existing: Option<&TeamRevision>,
    input: &SaveOrgTeamInput,
    now: i64,
) -> Result<TeamRevision, ForgeError> {
    let landing = crate::org_snapshot::resolve_landing(
        input.landing.as_ref(),
        existing.and_then(|r| r.landing.as_ref()),
    )?;
    let claim_gate = input.claim_gate.or_else(|| existing.map(|r| r.claim_gate)).unwrap_or(false);
    let mut membership_policy = existing
        .map(|r| r.membership_policy.clone())
        .unwrap_or_default();
    membership_policy.max_active_agents = v.max_active_agents;
    membership_policy.allow_temporary_agents = v.allow_temporary_agents;
    membership_policy.max_members = membership_policy.max_members.max(v.members.len() as u32);
    let mut rev = TeamRevision {
        claim_gate,
        landing: Some(landing),
        team_id: team_id.clone(),
        revision: revision_num,
        identity: TeamIdentity {
            name: v.name,
            version: existing
                .map(|r| r.identity.version.clone())
                .unwrap_or_else(|| "1.0.0".into()),
            description: v.description,
        },
        members: v.members,
        coordination: v.coordination,
        membership_policy,
        selection_policy: existing
            .map(|r| r.selection_policy.clone())
            .unwrap_or_default(),
        communication_policy: existing
            .map(|r| r.communication_policy.clone())
            .unwrap_or_default(),
        execution_policy: existing
            .map(|r| r.execution_policy.clone())
            .unwrap_or_default(),
        evolution_policy: existing
            .map(|r| r.evolution_policy.clone())
            .unwrap_or_default(),
        org_edges: v.edges,
        approver_title: v.approver_title,
        content_hash: String::new(),
        created_at: now,
    };
    rev.content_hash = compute_team_revision_hash(&rev);
    Ok(rev)
}

impl TeamService {
    pub fn save_org_template(&self, input: &SaveOrgTeamInput) -> Result<Value, ForgeError> {
        let registry = AgentRegistry::new(self.storage().clone());
        let explicit_id = opt_trim(input.id.as_deref());
        if let Some(id) = &explicit_id {
            validate_org_team_id(id)?;
            if id.starts_with("builtin:") {
                return Err(invalid("builtin team templates cannot be saved or created here"));
            }
        }
        let existing_def = match &explicit_id {
            Some(id) => self.storage().get_team_definition(id)?,
            None => None,
        };

        let (team_id, prev_rev, rev_num) = match &existing_def {
            None => (
                TeamId::from(explicit_id.unwrap_or_else(fresh_custom_team_id)),
                None,
                1,
            ),
            Some(def) => {
                if def.status != TeamDefinitionStatus::Active {
                    return Err(invalid(format!("team is not active and cannot be saved: {}", def.id)));
                }
                let base = input.base_revision.ok_or_else(|| {
                    invalid("baseRevision is required when updating an existing team")
                })?;
                if base != def.active_revision {
                    return Err(invalid(format!(
                        "stale baseRevision {base}; current active revision is {}",
                        def.active_revision
                    )));
                }
                let prev = self.active_revision(def.id.as_str())?;
                (def.id.clone(), Some(prev), def.active_revision + 1)
            }
        };

        let validated = validate_org_input(input, prev_rev.as_ref(), &registry)?;
        let now = now_millis();
        let rev = build_revision(&team_id, rev_num, validated, prev_rev.as_ref(), input, now)?;
        let json = serde_json::to_string(&rev)?;
        match &existing_def {
            None => {
                let def = TeamDefinition {
                    id: team_id,
                    name: rev.identity.name.clone(),
                    description: rev.identity.description.clone(),
                    active_revision: 1,
                    status: TeamDefinitionStatus::Active,
                    created_at: now,
                    updated_at: now,
                };
                self.storage()
                    .insert_team_with_revision(&def, &rev, &json)?;
            }
            Some(_) => {
                self.storage().insert_team_revision_and_activate(
                    &rev,
                    &json,
                    &rev.identity.name,
                    &rev.identity.description,
                    now,
                )?;
            }
        }
        self.org_team_detail(rev.team_id.as_str())
    }

    pub fn org_team_detail(&self, id: &str) -> Result<Value, ForgeError> {
        let def = self.get(id)?;
        if def.status == TeamDefinitionStatus::Temporary {
            return Err(invalid(format!("team is not an org template: {id}")));
        }
        let rev = self.active_revision(id)?;
        Ok(org_view::team_detail_json(self.storage(), &def, &rev))
    }

    pub fn list_org_teams(&self, include_archived: bool) -> Result<Vec<Value>, ForgeError> {
        let mut defs = self.storage().list_team_definitions(true)?;
        defs.retain(|d| match d.status {
            TeamDefinitionStatus::Active => true,
            TeamDefinitionStatus::Archived => include_archived,
            TeamDefinitionStatus::Temporary => false,
        });
        defs.sort_by(|a, b| {
            let ba = a.id.as_str().starts_with("builtin:");
            let bb = b.id.as_str().starts_with("builtin:");
            bb.cmp(&ba)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.id.as_str().cmp(b.id.as_str()))
        });
        let mut out = Vec::with_capacity(defs.len());
        for def in &defs {
            let member_count = self
                .storage()
                .get_team_revision(def.id.as_str(), def.active_revision)?
                .map(|r| r.members.len())
                .unwrap_or(0);
            out.push(org_view::team_summary_json(def, member_count));
        }
        Ok(out)
    }

    pub fn duplicate_org_team(&self, id: &str, name: Option<&str>) -> Result<Value, ForgeError> {
        let source = self.get(id)?;
        if source.status == TeamDefinitionStatus::Temporary {
            return Err(invalid(format!("team is not an org template: {id}")));
        }
        let new_id = fresh_custom_team_id();
        self.duplicate(id, &new_id, name)?;
        self.org_team_detail(&new_id)
    }

    pub fn archive_org_team(&self, id: &str) -> Result<(), ForgeError> {
        let def = self.get(id)?;
        if def.id.as_str().starts_with("builtin:") {
            return Err(invalid("builtin team templates cannot be archived"));
        }
        let changed = self.storage().set_team_status(
            def.id.as_str(),
            TeamDefinitionStatus::Archived,
            now_millis(),
        )?;
        if !changed {
            return Err(invalid(format!("team not found: {id}")));
        }
        Ok(())
    }

    pub fn ensure_org_builtin_team(&self) -> Result<(), ForgeError> {
        if self
            .storage()
            .get_team_definition(BUILTIN_ORG_TEAM_ID)?
            .is_some()
        {
            return Ok(());
        }
        let input = org_seed::builtin_org_input();
        let registry = AgentRegistry::new(self.storage().clone());
        let validated = validate_org_input(&input, None, &registry)?;
        let now = now_millis();
        let team_id = TeamId::from(BUILTIN_ORG_TEAM_ID);
        let rev = build_revision(&team_id, 1, validated, None, &input, now)?;
        let def = TeamDefinition {
            id: team_id,
            name: rev.identity.name.clone(),
            description: rev.identity.description.clone(),
            active_revision: 1,
            status: TeamDefinitionStatus::Active,
            created_at: now,
            updated_at: now,
        };
        let json = serde_json::to_string(&rev)?;
        match self.storage().insert_team_with_revision(&def, &rev, &json) {
            Ok(()) => Ok(()),
            Err(_) if self.storage().get_team_definition(BUILTIN_ORG_TEAM_ID)?.is_some() => Ok(()),
            Err(e) => Err(e.into()),
        }
    }

    /// Frozen org snapshot for Mission `policy.org`. Pins active team revision and,
    /// for every slot, a concrete existing non-archived agent revision number.
    pub fn build_org_policy_snapshot(&self, team_id: &str) -> Result<Value, ForgeError> {
        let def = self.get(team_id)?;
        if def.status != TeamDefinitionStatus::Active {
            return Err(invalid(format!("team template is not active: {team_id}")));
        }
        let rev = self.active_revision(team_id)?;
        let registry = AgentRegistry::new(self.storage().clone());
        let mut slots = Vec::with_capacity(rev.members.len());
        for m in &rev.members {
            let agent = registry.get(m.agent_id.as_str())?;
            if agent.status == AgentDefinitionStatus::Archived {
                return Err(invalid(format!("slot agent is archived: {}", agent.id)));
            }
            let rev_num = m.revision.unwrap_or(agent.active_revision);
            registry.revision(agent.id.as_str(), rev_num)?;
            slots.push(json!({
                "slotId": member_slot_key(m.slot_id.as_deref(), m.agent_id.as_str()),
                "agentId": m.agent_id.as_str(),
                "agentRevision": rev_num,
                "parentSlot": m.parent_slot,
                "maxSwarm": m.max_swarm,
                "responsibility": m.responsibility,
                "overrides": m.overrides,
            }));
        }
        let mut snap = json!({
            "teamId": def.id.as_str(),
            "teamRevision": rev.revision,
            "approverTitle": rev.approver_title,
            "maxActiveAgents": rev.membership_policy.max_active_agents,
            "allowTemporaryAgents": rev.membership_policy.allow_temporary_agents,
            "edges": rev.org_edges,
            "slots": slots,
        });
        if let Some(obj) = snap.as_object_mut() {
            obj.extend(crate::org_snapshot::snapshot_extras(&rev));
        }
        Ok(snap)
    }
}
