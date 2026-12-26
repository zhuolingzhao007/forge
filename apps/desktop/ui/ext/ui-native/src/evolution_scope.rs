//! Scope helpers for evolution routes: project view filtering and explicit
//! `(scope_kind, scope_id)` resolution for promote/rollback.

use forge_application::evolution::{
    project_bindable_str, proposal_project_id, resolve_scope_target, KnowledgeScopeOverride,
};
use forge_domain::{
    ActiveRevisionPointer, EvolutionProposal, ImprovementOpportunity, PromotionRecord,
};
use serde_json::Value;
use std::collections::HashMap;

fn param_str<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub(crate) fn param_project_id(params: &Value) -> Option<String> {
    param_str(params, "project_id")
        .or_else(|| param_str(params, "projectId"))
        .map(str::to_string)
}

/// True only when caller explicitly requested project view filtering.
pub(crate) fn project_view_id(params: &Value) -> Option<Option<String>> {
    if param_str(params, "view_scope") == Some("project") {
        Some(param_project_id(params))
    } else {
        None
    }
}

pub fn filter_opportunities(
    items: Vec<ImprovementOpportunity>,
    params: &Value,
) -> Vec<ImprovementOpportunity> {
    match project_view_id(params) {
        Some(Some(pid)) => items.into_iter().filter(|o| o.project_id == pid).collect(),
        Some(None) => Vec::new(),
        None => items,
    }
}

pub fn filter_proposals(
    items: Vec<EvolutionProposal>,
    opp_projects: &HashMap<String, String>,
    params: &Value,
) -> Vec<EvolutionProposal> {
    if project_view_id(params).is_none() {
        return items;
    }
    let want = project_view_id(params).flatten();
    items
        .into_iter()
        .filter(|p| {
            let opp_pid = p
                .opportunity_id
                .as_ref()
                .and_then(|id| opp_projects.get(id.as_str()))
                .map(String::as_str);
            let item_pid = proposal_project_id(p, opp_pid);
            match &want {
                Some(pid) => item_pid.as_deref() == Some(pid.as_str()) || item_pid.is_none(),
                None => item_pid.is_none(),
            }
        })
        .collect()
}

pub fn filter_pointers(
    items: Vec<ActiveRevisionPointer>,
    params: &Value,
) -> Vec<ActiveRevisionPointer> {
    match project_view_id(params) {
        Some(Some(pid)) => items
            .into_iter()
            .filter(|p| {
                (p.scope_kind == "project" && p.scope_id == pid) || p.scope_kind == "global"
            })
            .collect(),
        Some(None) => items
            .into_iter()
            .filter(|p| p.scope_kind == "global")
            .collect(),
        None => items,
    }
}

pub fn filter_promotions(items: Vec<PromotionRecord>, params: &Value) -> Vec<PromotionRecord> {
    match project_view_id(params) {
        Some(Some(pid)) => items
            .into_iter()
            .filter(|p| {
                let sk = p
                    .evidence_json
                    .get("scope_kind")
                    .and_then(|v| v.as_str())
                    .unwrap_or("global");
                (sk == "project"
                    && p.evidence_json.get("scope_id").and_then(|v| v.as_str())
                        == Some(pid.as_str()))
                    || sk == "global"
            })
            .collect(),
        Some(None) => items
            .into_iter()
            .filter(|p| {
                p.evidence_json.get("scope_kind").and_then(|v| v.as_str()) != Some("project")
            })
            .collect(),
        None => items,
    }
}

/// Decide promotion scope from explicit `scope_mode` (else proposal
/// `scope_preference`, else project default for project-bindable kinds),
/// preferring the proposal's own project over whichever project is currently open.
pub fn promote_scope(
    proposal: &EvolutionProposal,
    opportunity_project_id: Option<&str>,
    params: &Value,
    settings_project_id: Option<&str>,
) -> (String, String, Option<KnowledgeScopeOverride>) {
    let proposal_pid = proposal_project_id(proposal, opportunity_project_id);
    let mode = param_str(params, "scope_mode")
        .map(str::to_string)
        .or_else(|| {
            proposal
                .proposed_change
                .get("scope_preference")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        });
    // When the proposal explicitly belongs to a project and caller did not
    // override scope, apply to that project rather than the open project.
    let pid_for_project = if mode.as_deref() == Some("global") {
        None
    } else {
        proposal_pid.or_else(|| {
            param_project_id(params).or_else(|| settings_project_id.map(str::to_string))
        })
    };
    let (scope_kind, scope_id) = resolve_scope_target(
        proposal.target_kind,
        mode.as_deref(),
        pid_for_project.as_deref(),
    );
    let scope_override = if scope_kind == "project" {
        Some(KnowledgeScopeOverride::Project(scope_id.clone()))
    } else {
        Some(KnowledgeScopeOverride::Global)
    };
    (scope_kind, scope_id, scope_override)
}

/// Rollback scope: explicit scope_kind/scope_id params win; otherwise pick the
/// active pointer matching the requested project, or the single existing pointer.
pub fn rollback_scope(
    active_pointers: &[ActiveRevisionPointer],
    target_kind: &str,
    target_id: &str,
    params: &Value,
    current_project_id: Option<&str>,
) -> (String, String) {
    if param_str(params, "scope_kind").is_some() {
        return (
            param_str(params, "scope_kind")
                .unwrap_or("global")
                .to_string(),
            param_str(params, "scope_id").unwrap_or("*").to_string(),
        );
    }
    let matching: Vec<&ActiveRevisionPointer> = active_pointers
        .iter()
        .filter(|p| p.target_kind == target_kind && p.target_id == target_id)
        .collect();
    let mode = param_str(params, "scope_mode");
    if mode == Some("global") {
        return ("global".to_string(), "*".to_string());
    }
    let wanted_pid = if mode == Some("project") {
        param_project_id(params).or_else(|| current_project_id.map(str::to_string))
    } else {
        param_project_id(params)
    };
    if let Some(pid) = wanted_pid.as_deref() {
        if let Some(p) = matching
            .iter()
            .find(|p| p.scope_kind == "project" && p.scope_id == pid)
        {
            return (p.scope_kind.clone(), p.scope_id.clone());
        }
    }
    if matching.len() == 1 {
        return (matching[0].scope_kind.clone(), matching[0].scope_id.clone());
    }
    if project_bindable_str(target_kind) {
        if let Some(pid) = current_project_id {
            if matching
                .iter()
                .any(|p| p.scope_kind == "project" && p.scope_id == pid)
            {
                return ("project".to_string(), pid.to_string());
            }
        }
    }
    ("global".to_string(), "*".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn opp(project_id: &str) -> ImprovementOpportunity {
        serde_json::from_value(json!({
            "id": "opp-1", "key": "k", "category": "context", "observation_kind": "repeated_command",
            "fingerprint": "0".repeat(64), "occurrence_count": 2, "distinct_runs": 1,
            "confidence": 0.6, "estimated_benefit": {}, "status": "open", "revision": 1,
            "created_at": 1, "updated_at": 1, "project_id": project_id
        }))
        .unwrap()
    }

    #[test]
    fn view_scope_project_filters_only_explicit_project_view() {
        let items = vec![opp("p1"), opp("p2")];
        assert_eq!(filter_opportunities(items.clone(), &json!({})).len(), 2);
        assert_eq!(
            filter_opportunities(
                items.clone(),
                &json!({"view_scope": "project", "project_id": "p1"})
            )
            .len(),
            1
        );
        assert_eq!(
            filter_opportunities(items, &json!({"view_scope": "project"})).len(),
            0
        );
    }

    #[test]
    fn promote_scope_prefers_proposal_project_over_current() {
        let proposal = serde_json::from_value::<EvolutionProposal>(json!({
            "id": "pr1", "target_kind": "skill", "target_id": "s1", "hypothesis": "h",
            "proposed_change": {"kind": "skill", "project_scope_id": "proj-a"},
            "risk": "low", "status": "candidate", "revision": 1, "created_at": 1, "updated_at": 1
        }))
        .unwrap();
        let (kind, id, _) = promote_scope(
            &proposal,
            None,
            &json!({"project_id": "proj-b"}),
            Some("proj-b"),
        );
        assert_eq!((kind.as_str(), id.as_str()), ("project", "proj-a"));
        let (kind, id, _) = promote_scope(
            &proposal,
            None,
            &json!({"project_id": "proj-b", "scope_mode": "global"}),
            Some("proj-b"),
        );
        assert_eq!((kind.as_str(), id.as_str()), ("global", "*"));
    }

    #[test]
    fn runtime_targets_always_promote_globally() {
        let proposal = serde_json::from_value::<EvolutionProposal>(json!({
            "id": "pr2", "target_kind": "tool", "target_id": "global", "hypothesis": "h",
            "proposed_change": {"config": {}}, "risk": "low", "status": "candidate",
            "revision": 1, "created_at": 1, "updated_at": 1
        }))
        .unwrap();
        let (kind, id, _) = promote_scope(
            &proposal,
            None,
            &json!({"project_id": "p1", "scope_mode": "project"}),
            None,
        );
        assert_eq!((kind.as_str(), id.as_str()), ("global", "*"));
    }

    #[test]
    fn bridge_promote_and_list_scope_filter_and_project_rollback() {
        let base = std::env::temp_dir().join(format!(
            "forge-scope-route-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let forge = crate::forge_for(&data).unwrap();
        forge.agents().ensure_builtins().unwrap();
        let proposal = forge
            .evolution()
            .create_skill_candidate_in_scope(
                None,
                "scope-skill",
                "---\nname: scope-skill\ndescription: s\n---\nPROJECT BODY",
                None,
                "route scope test",
                Some("p1"),
            )
            .unwrap();
        let promoted: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/promote",
                &json!({
                    "proposal_id": proposal.id.as_str(),
                    "approved_by": "tester",
                    "scope_mode": "project",
                    "project_id": "p1",
                    "force": true,
                    "override_reason": "test project scope",
                }),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(promoted["active"]["scope_kind"], "project");
        assert_eq!(promoted["active"]["scope_id"], "p1");
        assert!(data
            .join("project_skills/p1/scope-skill/SKILL.md")
            .is_file());
        let list_p1: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/proposals",
                &json!({"view_scope": "project", "project_id": "p1"}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(list_p1["proposals"].as_array().unwrap().len(), 1);
        let list_p2: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/proposals",
                &json!({"view_scope": "project", "project_id": "p2"}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(list_p2["proposals"].as_array().unwrap().len(), 0);
        let active_p1: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/active",
                &json!({"view_scope": "project", "project_id": "p1"}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(active_p1["active"].as_array().unwrap().len(), 1);
        assert_eq!(active_p1["active"][0]["scope_kind"], "project");
        crate::engineering::evolution::handle(
            "/evolution/rollback",
            &json!({"target_kind": "skill", "target_id": "scope-skill", "project_id": "p1"}),
            &data,
        )
        .unwrap();
        assert!(!data.join("project_skills/p1/scope-skill").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn insights_apply_allows_same_rule_in_two_projects_and_payload_filters_runs() {
        let base = std::env::temp_dir().join(format!(
            "forge-insight-scope-{}-{}",
            std::process::id(),
            forge_domain::now_millis()
        ));
        let data = base.join("data");
        std::fs::create_dir_all(&data).unwrap();
        let forge = crate::forge_for(&data).unwrap();
        let ws1 = base.join("ws1");
        let ws2 = base.join("ws2");
        std::fs::create_dir_all(&ws1).unwrap();
        std::fs::create_dir_all(&ws2).unwrap();
        let proj1 = forge.projects.open_project(&ws1).unwrap();
        let proj2 = forge.projects.open_project(&ws2).unwrap();
        forge
            .runs
            .create_run(
                &proj1.id,
                "task one",
                forge_domain::ExecutionStrategy::Focused,
                forge_domain::RiskLevel::Low,
                None,
            )
            .unwrap();
        forge
            .runs
            .create_run(
                &proj2.id,
                "task two",
                forge_domain::ExecutionStrategy::Focused,
                forge_domain::RiskLevel::Low,
                None,
            )
            .unwrap();
        let payload =
            crate::evolution_insights::build_analysis_payload(&forge, 10, Some(proj1.id.as_str()))
                .unwrap();
        assert_eq!(payload["runAggregate"]["runs"], 1, "payload: {payload}");
        assert_eq!(payload["runs"][0]["projectId"], json!(proj1.id.as_str()));
        let all_payload =
            crate::evolution_insights::build_analysis_payload(&forge, 10, None).unwrap();
        assert_eq!(all_payload["runAggregate"]["runs"], 2);
        let finding = json!([{
            "area": "workflow", "priority": "high", "title": "先跑定向测试",
            "evidence": "本项目构建慢", "suggestion": "先定向测试", "targetKind": "knowledge",
            "rule": "先跑 cargo test -p 定向测试", "scope": "project"
        }]);
        for pid in [proj1.id.as_str(), proj2.id.as_str()] {
            let out: Value = serde_json::from_str(
                &crate::evolution_insights::apply_route(
                    &data,
                    &json!({"findings": finding, "projectId": pid}),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(out["created"].as_array().unwrap().len(), 1, "{pid}: {out}");
            assert_eq!(out["skipped"].as_array().unwrap().len(), 0);
        }
        let global_finding = json!([{
            "area": "workflow", "priority": "low", "title": "全局规则", "scope": "global",
            "targetKind": "knowledge", "rule": "全局通用规则"
        }]);
        let gout: Value = serde_json::from_str(
            &crate::evolution_insights::apply_route(
                &data,
                &json!({"findings": global_finding, "projectId": proj1.id.as_str()}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(gout["created"].as_array().unwrap().len(), 1);
        let pa: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/proposals",
                &json!({"view_scope": "project", "project_id": proj1.id.as_str()}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(pa["proposals"].as_array().unwrap().len(), 2);
        let p1_only_finding = json!([{
            "area": "context", "priority": "low", "title": "P1-专属规则", "scope": "project",
            "targetKind": "knowledge", "rule": "仅 p1 适用的上下文规则"
        }]);
        let extra: Value = serde_json::from_str(
            &crate::evolution_insights::apply_route(
                &data,
                &json!({"findings": p1_only_finding, "projectId": proj1.id.as_str()}),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(extra["created"].as_array().unwrap().len(), 1);
        let p2_view: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/proposals",
                &json!({"view_scope": "project", "project_id": proj2.id.as_str()}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        let p2_titles: Vec<&str> = p2_view["proposals"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["proposed_change"]["title"].as_str())
            .collect();
        assert!(
            !p2_titles.contains(&"P1-专属规则"),
            "p1 提案泄漏到 p2 视图: {p2_titles:?}"
        );
        assert!(
            p2_titles.contains(&"全局规则"),
            "全局提案应在本项目视图可见: {p2_titles:?}"
        );
        let all: Value = serde_json::from_str(
            &crate::engineering::evolution::handle(
                "/evolution/proposals",
                &json!({"view_scope": "all"}),
                &data,
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(all["proposals"].as_array().unwrap().len(), 4);
        let _ = std::fs::remove_dir_all(&base);
    }
}
