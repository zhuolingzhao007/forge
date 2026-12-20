use crate::ids::TaskId;
use crate::models::{Task, TaskStatus};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Default, Clone)]
pub struct TaskGraph {
    pub tasks: HashMap<TaskId, Task>,
    pub dependents: HashMap<TaskId, HashSet<TaskId>>,
}

#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct PlanLintReport {
    pub errors: Vec<String>,
    pub warnings: Vec<String>,
}

impl PlanLintReport {
    pub fn is_ok(&self) -> bool {
        self.errors.is_empty()
    }
}

impl TaskGraph {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_task(&mut self, task: Task) -> Result<(), String> {
        if self.tasks.contains_key(&task.id) {
            return Err(format!("duplicate task id: {}", task.id));
        }
        for dep in &task.dependencies {
            if !self.tasks.contains_key(dep) {
                return Err(format!("task {} depends on missing task {dep}", task.id));
            }
            self.dependents.entry(dep.clone()).or_default().insert(task.id.clone());
        }
        if task.dependencies.contains(&task.id) {
            return Err(format!("task {} depends on itself", task.id));
        }
        let id = task.id.clone();
        self.tasks.insert(id.clone(), task);
        if let Err(err) = self.ensure_acyclic() {
            self.remove_task(&id);
            return Err(err);
        }
        Ok(())
    }

    pub fn remove_task(&mut self, id: &TaskId) -> Option<Task> {
        let task = self.tasks.remove(id)?;
        for dep in &task.dependencies {
            if let Some(set) = self.dependents.get_mut(dep) {
                set.remove(id);
            }
        }
        if let Some(deps) = self.dependents.remove(id) {
            for child in deps {
                if let Some(child_task) = self.tasks.get_mut(&child) {
                    child_task.dependencies.retain(|d| d != id);
                }
            }
        }
        Some(task)
    }

    pub fn add_dependency(&mut self, task: &TaskId, dependency: &TaskId) -> Result<(), String> {
        if task == dependency {
            return Err("task cannot depend on itself".into());
        }
        if !self.tasks.contains_key(task) || !self.tasks.contains_key(dependency) {
            return Err("unknown task in dependency".into());
        }
        let task_ref = self.tasks.get_mut(task).unwrap();
        if task_ref.dependencies.contains(dependency) {
            return Ok(());
        }
        task_ref.dependencies.push(dependency.clone());
        self.dependents.entry(dependency.clone()).or_default().insert(task.clone());
        if let Err(err) = self.ensure_acyclic() {
            let task_ref = self.tasks.get_mut(task).unwrap();
            task_ref.dependencies.retain(|d| d != dependency);
            if let Some(set) = self.dependents.get_mut(dependency) {
                set.remove(task);
            }
            return Err(err);
        }
        Ok(())
    }

    pub fn ensure_acyclic(&self) -> Result<(), String> {
        let mut indegree: HashMap<TaskId, usize> = self
            .tasks
            .keys()
            .map(|id| (id.clone(), self.tasks[id].dependencies.len()))
            .collect();
        let mut queue: VecDeque<TaskId> = indegree
            .iter()
            .filter(|(_, deg)| **deg == 0)
            .map(|(id, _)| id.clone())
            .collect();
        let mut visited: HashSet<TaskId> = HashSet::new();
        while let Some(id) = queue.pop_front() {
            visited.insert(id.clone());
            if let Some(children) = self.dependents.get(&id) {
                for child in children {
                    if let Some(deg) = indegree.get_mut(child) {
                        *deg -= 1;
                        if *deg == 0 {
                            queue.push_back(child.clone());
                        }
                    }
                }
            }
        }
        if visited.len() != self.tasks.len() {
            let remaining: Vec<String> = self
                .tasks
                .keys()
                .filter(|id| !visited.contains(*id))
                .map(|id| id.to_string())
                .take(5)
                .collect();
            return Err(format!("task graph has a cycle involving: {}", remaining.join(", ")));
        }
        Ok(())
    }

    pub fn ready_tasks(&self) -> Vec<&Task> {
        self.tasks
            .values()
            .filter(|t| matches!(t.status, TaskStatus::Pending | TaskStatus::Ready))
            .filter(|t| {
                t.dependencies.iter().all(|dep| {
                    self.tasks
                        .get(dep)
                        .map(|d| d.status == TaskStatus::Succeeded)
                        .unwrap_or(false)
                })
            })
            .collect()
    }

    pub fn downstream(&self, id: &TaskId) -> Vec<TaskId> {
        let mut seen = HashSet::new();
        let mut stack = vec![id.clone()];
        while let Some(current) = stack.pop() {
            if let Some(children) = self.dependents.get(&current) {
                for child in children {
                    if seen.insert(child.clone()) {
                        stack.push(child.clone());
                    }
                }
            }
        }
        seen.into_iter().collect()
    }

    /// Weighted critical-path height for every task: the longest remaining chain of
    /// dependent work (kind-weighted) starting at this task. Used by the scheduler to
    /// run tasks on the critical path first instead of merely counting fan-out.
    pub fn critical_heights(&self) -> HashMap<TaskId, usize> {
        fn weight(kind: crate::models::TaskKind) -> usize {
            use crate::models::TaskKind;
            match kind {
                TaskKind::Implement => 3,
                TaskKind::Test => 2,
                TaskKind::Integrate => 3,
                TaskKind::Design | TaskKind::Specify => 2,
                TaskKind::Verify | TaskKind::Review | TaskKind::Explore | TaskKind::Analyze | TaskKind::Audit => 1,
                TaskKind::Custom => 2,
            }
        }
        fn height(
            id: &TaskId,
            tasks: &HashMap<TaskId, Task>,
            dependents: &HashMap<TaskId, HashSet<TaskId>>,
            memo: &mut HashMap<TaskId, usize>,
        ) -> usize {
            if let Some(value) = memo.get(id) {
                return *value;
            }
            let own = tasks.get(id).map(|t| weight(t.kind)).unwrap_or(1);
            let downstream = dependents
                .get(id)
                .map(|kids| kids.iter().map(|kid| height(kid, tasks, dependents, memo)).max().unwrap_or(0))
                .unwrap_or(0);
            let value = own + downstream;
            memo.insert(id.clone(), value);
            value
        }
        let mut memo = HashMap::new();
        for id in self.tasks.keys() {
            height(id, &self.tasks, &self.dependents, &mut memo);
        }
        memo
    }

    /// Longest path length in number of nodes from a root to any sink.
    pub fn critical_path_len(&self) -> usize {
        fn depth(
            id: &TaskId,
            tasks: &HashMap<TaskId, Task>,
            memo: &mut HashMap<TaskId, usize>,
        ) -> usize {
            if let Some(v) = memo.get(id) {
                return *v;
            }
            let mut best = 0;
            if let Some(task) = tasks.get(id) {
                for dep in &task.dependencies {
                    best = best.max(depth(dep, tasks, memo));
                }
            }
            let value = best + 1;
            memo.insert(id.clone(), value);
            value
        }
        let mut memo = HashMap::new();
        self.tasks.keys().map(|id| depth(id, &self.tasks, &mut memo)).max().unwrap_or(0)
    }

    pub fn lint(&self) -> PlanLintReport {
        let mut report = PlanLintReport::default();
        for (id, task) in &self.tasks {
            if task.objective.trim().is_empty() {
                report.errors.push(format!("task {id} has an empty objective"));
            }
            for dep in &task.dependencies {
                if !self.tasks.contains_key(dep) {
                    report.errors.push(format!("task {id} depends on missing task {dep}"));
                }
            }
            if task.dependencies.contains(id) {
                report.errors.push(format!("task {id} depends on itself"));
            }
        }
        if let Err(err) = self.ensure_acyclic() {
            report.errors.push(err);
        }
        // shared write paths without ordering
        let ids: Vec<&TaskId> = self.tasks.keys().collect();
        for i in 0..ids.len() {
            for j in (i + 1)..ids.len() {
                let a = &self.tasks[ids[i]];
                let b = &self.tasks[ids[j]];
                let overlap: Vec<&String> =
                    a.scope.write.iter().filter(|p| b.scope.write.contains(p)).collect();
                if overlap.is_empty() {
                    continue;
                }
                let ordered = self.downstream(ids[i]).contains(ids[j])
                    || self.downstream(ids[j]).contains(ids[i]);
                if !ordered {
                    report.warnings.push(format!(
                        "tasks {} and {} write overlapping paths {:?} without dependency ordering",
                        a.id, b.id, overlap
                    ));
                }
            }
        }
        if self.critical_path_len() > 8 {
            report
                .warnings
                .push(format!("critical path has {} tasks; consider splitting", self.critical_path_len()));
        }
        report
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{AcceptanceId, RunId, TaskId};
    use crate::models::{FileScope, RiskLevel, TaskKind, TaskStatus};

    fn task(id: &str, deps: &[&str]) -> Task {
        Task {
            id: TaskId::from(id),
            run_id: RunId::from("run"),
            objective: format!("do {id}"),
            kind: TaskKind::Implement,
            status: TaskStatus::Pending,
            dependencies: deps.iter().map(|d| TaskId::from(*d)).collect(),
            profile: "worker".into(),
            skills: vec![],
            scope: FileScope::default(),
            isolation: "shared".into(),
            risk: RiskLevel::Low,
            acceptance: Vec::<AcceptanceId>::new(),
            resources: vec![],
            revision: 0,
        }
    }

    #[test]
    fn ready_tasks_follow_dependencies() {
        let mut g = TaskGraph::new();
        g.add_task(task("a", &[])).unwrap();
        g.add_task(task("b", &["a"])).unwrap();
        assert_eq!(g.ready_tasks().len(), 1);
        g.tasks.get_mut(&TaskId::from("a")).unwrap().status = TaskStatus::Succeeded;
        assert_eq!(g.ready_tasks()[0].id.as_str(), "b");
    }

    #[test]
    fn rejects_missing_dependency_and_cycles() {
        let mut g = TaskGraph::new();
        assert!(g.add_task(task("a", &["missing"])).is_err());
        g.add_task(task("a", &[])).unwrap();
        g.add_task(task("b", &["a"])).unwrap();
        assert!(g.add_dependency(&TaskId::from("a"), &TaskId::from("b")).is_err());
        assert_eq!(g.tasks.len(), 2);
    }

    #[test]
    fn lint_flags_shared_unordered_writes_and_reports_critical_path() {
        let mut g = TaskGraph::new();
        let mut a = task("a", &[]);
        a.scope.write = vec!["src/lib.rs".into()];
        let mut b = task("b", &[]);
        b.scope.write = vec!["src/lib.rs".into()];
        g.add_task(a).unwrap();
        g.add_task(b).unwrap();
        let report = g.lint();
        assert_eq!(report.warnings.len(), 1);
        assert_eq!(g.critical_path_len(), 1);
    }
}
