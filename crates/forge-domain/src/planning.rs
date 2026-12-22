use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedPlan {
    pub objective: String,
    pub acceptance_criteria: Vec<ProposedAcceptance>,
    pub tasks: Vec<ProposedTask>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedAcceptance {
    pub id: String,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProposedTask {
    pub local_id: String,
    pub objective: String,
    #[serde(default)]
    pub depends_on: Vec<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub resources: Vec<String>,
    #[serde(default)]
    pub isolation: Option<String>,
    #[serde(default)]
    pub write_scope: Vec<String>,
    #[serde(default)]
    pub acceptance_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanError {
    pub path: String,
    pub code: String,
    pub message: String,
}

impl PlanError {
    fn new(path: &str, code: &str, message: impl Into<String>) -> Self {
        Self { path: path.into(), code: code.into(), message: message.into() }
    }
}

pub fn validate_plan(plan: &ProposedPlan) -> Vec<PlanError> {
    let mut errors = Vec::new();
    if plan.objective.trim().is_empty() {
        errors.push(PlanError::new("objective", "EMPTY_OBJECTIVE", "plan objective is required"));
    }
    let mut ac_ids = HashSet::new();
    for (i, ac) in plan.acceptance_criteria.iter().enumerate() {
        if ac.id.trim().is_empty() || ac.description.trim().is_empty() {
            errors.push(PlanError::new(&format!("acceptanceCriteria[{i}]"), "INVALID_ACCEPTANCE", "acceptance id and description are required"));
        }
        if !ac_ids.insert(ac.id.as_str()) {
            errors.push(PlanError::new(&format!("acceptanceCriteria[{i}].id"), "DUPLICATE_ACCEPTANCE", format!("duplicate acceptance id: {}", ac.id)));
        }
    }
    let mut task_ids = HashSet::new();
    for (i, task) in plan.tasks.iter().enumerate() {
        if task.local_id.trim().is_empty() {
            errors.push(PlanError::new(&format!("tasks[{i}].localId"), "INVALID_TASK_ID", "task localId is required"));
        }
        if !task_ids.insert(task.local_id.as_str()) {
            errors.push(PlanError::new(&format!("tasks[{i}].localId"), "DUPLICATE_TASK_ID", format!("duplicate task id: {}", task.local_id)));
        }
        if task.objective.trim().is_empty() {
            errors.push(PlanError::new(&format!("tasks[{i}].objective"), "EMPTY_OBJECTIVE", "task objective is required"));
        }
        if let Some(kind) = &task.kind {
            if !matches!(
                kind.as_str(),
                "explore" | "analyze" | "specify" | "design" | "implement" | "test" | "verify" | "review" | "integrate" | "audit" | "custom"
            ) {
                errors.push(PlanError::new(
                    &format!("tasks[{i}].kind"),
                    "INVALID_KIND",
                    format!("unknown task kind: {kind}"),
                ));
            }
        }
        if let Some(isolation) = &task.isolation {
            if !matches!(isolation.as_str(), "shared" | "layerfs" | "layer-fs" | "worktree") {
                errors.push(PlanError::new(
                    &format!("tasks[{i}].isolation"),
                    "INVALID_ISOLATION",
                    format!("unknown isolation mode: {isolation} (expected layerfs or shared)"),
                ));
            }
        }
        for (j, scope) in task.write_scope.iter().enumerate() {
            if scope.starts_with('/') || scope.split('/').any(|s| s == "..") {
                errors.push(PlanError::new(&format!("tasks[{i}].writeScope[{j}]"), "INVALID_SCOPE", format!("unsafe write scope: {scope}")));
            }
        }
        for (j, dep) in task.depends_on.iter().enumerate() {
            if dep == &task.local_id {
                errors.push(PlanError::new(&format!("tasks[{i}].dependsOn[{j}]"), "SELF_DEPENDENCY", format!("task {} depends on itself", task.local_id)));
            }
        }
        for (j, ac) in task.acceptance_ids.iter().enumerate() {
            if !ac_ids.contains(ac.as_str()) {
                errors.push(PlanError::new(&format!("tasks[{i}].acceptanceIds[{j}]"), "UNKNOWN_ACCEPTANCE", format!("unknown acceptance id: {ac}")));
            }
        }
    }
    for (i, task) in plan.tasks.iter().enumerate() {
        for (j, dep) in task.depends_on.iter().enumerate() {
            if !task_ids.contains(dep.as_str()) {
                errors.push(PlanError::new(&format!("tasks[{i}].dependsOn[{j}]"), "UNKNOWN_TASK", format!("referenced task {dep} does not exist")));
            }
        }
    }
    if plan.tasks.is_empty() {
        errors.push(PlanError::new("tasks", "EMPTY_PLAN", "plan must contain at least one task"));
        return errors;
    }
    // Kahn cycle check over proposed local ids
    let mut indegree: HashMap<&str, usize> = plan.tasks.iter().map(|t| (t.local_id.as_str(), t.depends_on.len())).collect();
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for task in &plan.tasks {
        for dep in &task.depends_on {
            if task_ids.contains(dep.as_str()) {
                children.entry(dep.as_str()).or_default().push(task.local_id.as_str());
            }
        }
    }
    let mut queue: Vec<&str> = indegree.iter().filter(|(_, d)| **d == 0).map(|(id, _)| *id).collect();
    let mut visited = 0usize;
    while let Some(id) = queue.pop() {
        visited += 1;
        if let Some(kids) = children.get(id) {
            for kid in kids {
                if let Some(deg) = indegree.get_mut(kid) {
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push(kid);
                    }
                }
            }
        }
    }
    if visited != plan.tasks.len() {
        errors.push(PlanError::new("tasks", "DEPENDENCY_CYCLE", "plan task graph contains a cycle"));
    }
    let covered: HashSet<&str> = plan.tasks.iter().flat_map(|t| t.acceptance_ids.iter().map(|s| s.as_str())).collect();
    for ac in &plan.acceptance_criteria {
        if !covered.contains(ac.id.as_str()) {
            errors.push(PlanError::new("acceptanceCriteria", "UNCOVERED_ACCEPTANCE", format!("acceptance {} is not mapped to any task", ac.id)));
        }
    }
    errors
}

pub fn plan_fingerprint(run_id: &str, plan: &ProposedPlan) -> String {
    let canonical = serde_json::to_string(plan).unwrap_or_default();
    let mut hasher = blake3::Hasher::new();
    hasher.update(run_id.as_bytes());
    hasher.update(canonical.as_bytes());
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ProposedPlan {
        ProposedPlan {
            objective: "Add feature".into(),
            acceptance_criteria: vec![ProposedAcceptance { id: "AC-1".into(), description: "works".into() }],
            tasks: vec![
                ProposedTask { local_id: "T1".into(), objective: "api".into(), depends_on: vec![], skills: vec![], kind: Some("implement".into()), resources: vec![], isolation: None, write_scope: vec!["src/api/**".into()], acceptance_ids: vec!["AC-1".into()] },
                ProposedTask { local_id: "T2".into(), objective: "ui".into(), depends_on: vec!["T1".into()], skills: vec![], kind: None, resources: vec![], isolation: Some("worktree".into()), write_scope: vec!["src/ui/**".into()], acceptance_ids: vec![] },
            ],
        }
    }

    #[test]
    fn validates_valid_and_cyclic_plans() {
        let plan = sample();
        assert!(validate_plan(&plan).is_empty());
        let mut bad = sample();
        bad.tasks[0].depends_on = vec!["T2".into()];
        let errors = validate_plan(&bad);
        assert!(errors.iter().any(|e| e.code == "DEPENDENCY_CYCLE"));
        let mut unknown = sample();
        unknown.tasks[0].depends_on = vec!["T9".into()];
        assert!(validate_plan(&unknown).iter().any(|e| e.code == "UNKNOWN_TASK"));
        let mut bad_path = sample();
        bad_path.tasks[0].write_scope = vec!["../escape".into()];
        assert!(validate_plan(&bad_path).iter().any(|e| e.code == "INVALID_SCOPE"));
        let mut bad_isolation = sample();
        bad_isolation.tasks[0].isolation = Some("container".into());
        assert!(validate_plan(&bad_isolation).iter().any(|e| e.code == "INVALID_ISOLATION"));
        let mut layerfs = sample();
        layerfs.tasks[0].isolation = Some("layerfs".into());
        assert!(validate_plan(&layerfs).is_empty());
    }

    #[test]
    fn rejects_unknown_fields_from_model() {
        let json = r#"{"objective":"x","acceptanceCriteria":[],"tasks":[],"approved":true}"#;
        assert!(serde_json::from_str::<ProposedPlan>(json).is_err());
    }
}
