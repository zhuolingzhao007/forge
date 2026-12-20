use forge_domain::planning::ProposedTask;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlanDiffReport {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub modified: Vec<String>,
    pub unchanged: Vec<String>,
    /// Tasks whose results must be revalidated (modified, removed, or transitive dependents).
    pub affected: Vec<String>,
}

fn signature(task: &ProposedTask) -> String {
    serde_json::to_string(&(
        &task.objective,
        &task.depends_on,
        &task.skills,
        &task.write_scope,
        &task.acceptance_ids,
    ))
    .unwrap_or_default()
}

pub fn diff_plans(old: &[ProposedTask], new: &[ProposedTask]) -> PlanDiffReport {
    let old_map: HashMap<&str, &ProposedTask> = old.iter().map(|t| (t.local_id.as_str(), t)).collect();
    let new_map: HashMap<&str, &ProposedTask> = new.iter().map(|t| (t.local_id.as_str(), t)).collect();
    let mut report = PlanDiffReport::default();
    for id in new_map.keys() {
        match old_map.get(id) {
            None => report.added.push(id.to_string()),
            Some(prev) if signature(prev) != signature(new_map[id]) => report.modified.push(id.to_string()),
            Some(_) => report.unchanged.push(id.to_string()),
        }
    }
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for task in old {
        for dep in &task.depends_on {
            children.entry(dep.as_str()).or_default().push(task.local_id.as_str());
        }
    }
    let mut roots: Vec<String> = Vec::new();
    for id in old_map.keys() {
        if !new_map.contains_key(id) {
            report.removed.push(id.to_string());
            roots.push(id.to_string());
        }
    }
    roots.extend(report.modified.iter().cloned());
    let mut affected: HashSet<String> = HashSet::new();
    let mut stack = roots;
    while let Some(id) = stack.pop() {
        if !affected.insert(id.clone()) {
            continue;
        }
        if let Some(kids) = children.get(id.as_str()) {
            for kid in kids {
                stack.push(kid.to_string());
            }
        }
    }
    let mut affected: Vec<String> = affected.into_iter().collect();
    affected.sort();
    report.affected = affected;
    for list in [&mut report.added, &mut report.removed, &mut report.modified, &mut report.unchanged] {
        list.sort();
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(id: &str, deps: &[&str], objective: &str) -> ProposedTask {
        ProposedTask {
            local_id: id.into(),
            objective: objective.into(),
            depends_on: deps.iter().map(|s| s.to_string()).collect(),
            skills: vec![],
            kind: None,
            resources: vec![],
            isolation: None,
            write_scope: vec![format!("src/{id}/**")],
            acceptance_ids: vec![],
        }
    }

    #[test]
    fn touched_task_invalidates_transitive_dependents() {
        let old = vec![task("A", &[], "a"), task("B", &["A"], "b"), task("C", &["B"], "c"), task("D", &[], "d")];
        let mut new = old.clone();
        new[0].objective = "a changed".into();
        new.push(task("E", &[], "e"));
        let report = diff_plans(&old, &new);
        assert_eq!(report.modified, vec!["A"]);
        assert_eq!(report.added, vec!["E"]);
        assert_eq!(report.unchanged, vec!["B", "C", "D"]);
        assert!(!report.affected.contains(&"D".to_string()));
        assert_eq!(report.affected, vec!["A", "B", "C"]);
        let removed = diff_plans(&old, &old[1..]);
        assert_eq!(removed.removed, vec!["A"]);
        assert_eq!(removed.affected, vec!["A", "B", "C"]);
    }
}
