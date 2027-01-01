//! Landing policy input resolution, validation, and extra `policy.org` snapshot keys.

use forge_domain::{ForgeError, OrgLandingPolicy, TeamRevision};
use serde::Deserialize;
use serde_json::{json, Map, Value};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgLandingInput {
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub approval: Option<String>,
    #[serde(default)]
    pub target_branch: Option<String>,
    #[serde(default)]
    pub allow_push: Option<bool>,
}

fn invalid(msg: impl Into<String>) -> ForgeError {
    ForgeError::InvalidInput(msg.into())
}

pub(crate) fn resolve_landing(
    input: Option<&OrgLandingInput>,
    existing: Option<&OrgLandingPolicy>,
) -> Result<OrgLandingPolicy, ForgeError> {
    let mut policy = existing.cloned().unwrap_or_default();
    if let Some(i) = input {
        if let Some(m) = &i.mode {
            policy.mode = m.trim().to_string();
        }
        if let Some(a) = &i.approval {
            policy.approval = a.trim().to_string();
        }
        if let Some(t) = &i.target_branch {
            let trimmed = t.trim();
            policy.target_branch = if trimmed.is_empty() {
                Some(String::new())
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(p) = i.allow_push {
            policy.allow_push = p;
        }
    }
    if !matches!(policy.mode.as_str(), "workspaceFiles" | "commitBranch") {
        return Err(invalid(format!("invalid landing.mode: {}", policy.mode)));
    }
    if !matches!(policy.approval.as_str(), "auto" | "human") {
        return Err(invalid(format!(
            "invalid landing.approval: {}",
            policy.approval
        )));
    }
    if policy.allow_push && policy.approval != "human" {
        return Err(invalid("landing allowPush requires human approval gate"));
    }
    if policy.allow_push && policy.mode != "commitBranch" {
        return Err(invalid("landing allowPush requires commitBranch mode"));
    }
    if policy
        .target_branch
        .as_deref()
        .is_some_and(|t| t.trim().is_empty())
    {
        return Err(invalid(
            "landing targetBranch must not be empty when provided",
        ));
    }
    Ok(policy)
}

pub(crate) fn snapshot_extras(rev: &TeamRevision) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert(
        "landing".into(),
        json!(rev.landing.clone().unwrap_or_default()),
    );
    m.insert("claimGate".into(), json!(rev.claim_gate));
    m.insert(
        "communication".into(),
        json!({
            "maxQuestionDepth": rev.communication_policy.max_question_depth,
            "maxFollowupsPerQuestion": rev.communication_policy.max_followups_per_question,
            "maxDelegationDepth": rev.communication_policy.max_delegation_depth,
        }),
    );
    m
}
