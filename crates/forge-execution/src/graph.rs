use forge_domain::*;
use forge_domain::paths::patterns_overlap;
use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::{Arc, Mutex};
use tokio::task::JoinSet;

#[derive(Clone, Default)]
pub struct FileLockManager {
    inner: Arc<Mutex<Vec<FileLock>>>,
}

struct FileLock {
    owner: TaskId,
    patterns: Vec<String>,
}

pub struct FileLease {
    manager: FileLockManager,
    owner: TaskId,
}

impl FileLockManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn try_acquire(&self, owner: &TaskId, patterns: &[String]) -> Result<FileLease, String> {
        if patterns.is_empty() {
            return Ok(FileLease { manager: self.clone(), owner: owner.clone() });
        }
        let mut locks = self.inner.lock().unwrap();
        for lock in locks.iter() {
            if &lock.owner == owner {
                continue;
            }
            for wanted in patterns {
                for held in &lock.patterns {
                    if patterns_overlap(wanted, held) {
                        return Err(format!(
                            "write scope {} conflicts with path {} held by task {}",
                            wanted, held, lock.owner
                        ));
                    }
                }
            }
        }
        locks.push(FileLock { owner: owner.clone(), patterns: patterns.to_vec() });
        Ok(FileLease { manager: self.clone(), owner: owner.clone() })
    }
}

impl Drop for FileLease {
    fn drop(&mut self) {
        let mut locks = self.manager.inner.lock().unwrap();
        locks.retain(|lock| &lock.owner != &self.owner);
    }
}

#[derive(Clone)]
pub struct ResourcePool {
    inner: Arc<Mutex<PoolInner>>,
}

impl Default for ResourcePool {
    fn default() -> Self {
        Self::new(HashMap::new())
    }
}

struct PoolInner {
    capacities: HashMap<String, usize>,
    used: HashMap<String, usize>,
}

pub struct ResourceLease {
    pool: ResourcePool,
    held: Vec<(String, u32)>,
}

impl ResourcePool {
    pub fn new(capacities: HashMap<String, usize>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(PoolInner {
                capacities,
                used: HashMap::new(),
            })),
        }
    }

    pub fn try_acquire(&self, requirements: &[ResourceRequirement]) -> Result<ResourceLease, String> {
        // Aggregate and sort so all callers acquire in one global order (deadlock-free).
        let mut needed: BTreeMap<&str, u32> = BTreeMap::new();
        for req in requirements {
            *needed.entry(req.key.as_str()).or_insert(0) += req.units.max(1);
        }
        let mut inner = self.inner.lock().unwrap();
        for (key, units) in &needed {
            let capacity = *inner.capacities.get(*key).unwrap_or(&0);
            let used = *inner.used.get(*key).unwrap_or(&0);
            if used + (*units as usize) > capacity {
                return Err(format!("resource {key} unavailable ({used}+{units} > {capacity})"));
            }
        }
        let mut held = Vec::new();
        for (key, units) in needed {
            *inner.used.entry(key.to_string()).or_insert(0) += units as usize;
            held.push((key.to_string(), units));
        }
        Ok(ResourceLease { pool: self.clone(), held })
    }
}

impl Drop for ResourceLease {
    fn drop(&mut self) {
        let mut inner = self.pool.inner.lock().unwrap();
        for (key, units) in &self.held {
            if let Some(used) = inner.used.get_mut(key) {
                *used = used.saturating_sub(*units as usize);
            }
        }
    }
}

pub struct SchedulerConfig {
    pub max_concurrent: usize,
    pub resources: HashMap<String, usize>,
}

impl Default for SchedulerConfig {
    fn default() -> Self {
        Self { max_concurrent: 2, resources: HashMap::new() }
    }
}

/// Deterministic affinity key used to keep related work on the same worker/order.
pub fn affinity_key(task: &Task) -> String {
    if let Some(resource) = task.resources.first() {
        return format!("res:{}", resource.key);
    }
    if let Some(skill) = task.skills.first() {
        return format!("skill:{skill}");
    }
    if let Some(scope) = task.scope.write.first() {
        let root = scope.split('/').next().unwrap_or(scope);
        return format!("scope:{root}");
    }
    format!("profile:{}", task.profile)
}

/// Event-driven DAG scheduler: dependencies + file ownership + resource admission.
pub async fn run_graph<F, Fut>(
    mut graph: TaskGraph,
    config: SchedulerConfig,
    executor: F,
) -> TaskGraph
where
    F: Fn(Task) -> Fut,
    Fut: Future<Output = TaskStatus> + Send + 'static,
{
    let max_concurrent = config.max_concurrent.max(1);
    let locks = FileLockManager::new();
    let pool = ResourcePool::new(config.resources);
    let mut running: JoinSet<(TaskId, TaskStatus)> = JoinSet::new();
    let mut leases: HashMap<TaskId, (ResourceLease, FileLease)> = HashMap::new();

    loop {
        // Admit as many ready tasks as possible.
        loop {
            if running.len() >= max_concurrent {
                break;
            }
            let mut ready: Vec<TaskId> = graph
                .tasks
                .values()
                .filter(|t| t.status == TaskStatus::Pending)
                .filter(|t| {
                    t.dependencies.iter().all(|dep| {
                        graph.tasks.get(dep).map(|d| d.status == TaskStatus::Succeeded).unwrap_or(false)
                    })
                })
                .map(|t| t.id.clone())
                .collect();
            if ready.is_empty() {
                break;
            }
            // Weighted critical-path height first, then affinity, then deterministic id.
            let heights = graph.critical_heights();
            let affinities: HashMap<TaskId, String> = ready.iter().map(|id| (id.clone(), affinity_key(&graph.tasks[id]))).collect();
            ready.sort_by(|a, b| {
                heights
                    .get(b)
                    .cmp(&heights.get(a))
                    .then_with(|| affinities[a].cmp(&affinities[b]))
                    .then_with(|| a.as_str().cmp(b.as_str()))
            });
            let mut started = false;
            for id in ready {
                let task = graph.tasks.get(&id).unwrap().clone();
                let Ok(file_lease) = locks.try_acquire(&id, &task.scope.write) else {
                    continue;
                };
                let Ok(res_lease) = pool.try_acquire(&task.resources) else {
                    continue;
                };
                leases.insert(id.clone(), (res_lease, file_lease));
                graph.tasks.get_mut(&id).unwrap().status = TaskStatus::Running;
                let fut = executor(task);
                let id_for_join = id.clone();
                running.spawn(async move {
                    let status = fut.await;
                    (id_for_join, status)
                });
                started = true;
                if running.len() >= max_concurrent {
                    break;
                }
            }
            if !started {
                break;
            }
        }

        if running.is_empty() {
            // No runnable tasks left: whatever is still pending is blocked by unmet
            // resources, failed dependencies, or conflicting leases.
            for task in graph.tasks.values_mut() {
                if task.status == TaskStatus::Pending {
                    task.status = TaskStatus::Blocked;
                }
            }
            break;
        }

        match running.join_next().await {
            Some(Ok((id, status))) => {
                leases.remove(&id);
                let final_status = match status {
                    TaskStatus::Succeeded => TaskStatus::Succeeded,
                    TaskStatus::Cancelled => TaskStatus::Cancelled,
                    _ => TaskStatus::Failed,
                };
                if let Some(task) = graph.tasks.get_mut(&id) {
                    task.status = final_status;
                }
            }
            Some(Err(join_err)) => {
                // A task future panicked: mark any Running task without a completion as failed.
                for task in graph.tasks.values_mut() {
                    if task.status == TaskStatus::Running {
                        task.status = TaskStatus::Failed;
                    }
                }
                leases.clear();
                eprintln!("[forge] scheduler task panicked: {join_err}");
            }
            None => break,
        }
    }
    graph
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_domain::paths::path_matches;
    use forge_domain::{AcceptanceId, FileScope, RiskLevel, RunId, TaskKind};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    fn task(id: &str, deps: &[&str], writes: &[&str], resources: Vec<ResourceRequirement>) -> Task {
        Task {
            id: TaskId::from(id),
            run_id: RunId::from("run"),
            objective: id.into(),
            kind: TaskKind::Implement,
            status: TaskStatus::Pending,
            dependencies: deps.iter().map(|d| TaskId::from(*d)).collect(),
            profile: "worker".into(),
            skills: vec![],
            scope: FileScope {
                write: writes.iter().map(|s| s.to_string()).collect(),
                ..FileScope::default()
            },
            isolation: "shared".into(),
            risk: RiskLevel::Low,
            acceptance: Vec::<AcceptanceId>::new(),
            resources,
            revision: 0,
        }
    }

    #[tokio::test]
    async fn respects_dependencies_and_runs_independent_tasks_in_parallel() {
        let mut graph = TaskGraph::new();
        graph.add_task(task("a", &[], &[], vec![])).unwrap();
        graph.add_task(task("b", &[], &[], vec![])).unwrap();
        graph.add_task(task("c", &["a", "b"], &[], vec![])).unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let order = Arc::new(Mutex::new(Vec::new()));
        let (active_c, max_c, order_c) = (active.clone(), max_active.clone(), order.clone());
        let out = run_graph(
            graph,
            SchedulerConfig { max_concurrent: 2, resources: HashMap::new() },
            move |task| {
                let active = active_c.clone();
                let max_active = max_c.clone();
                let order = order_c.clone();
                async move {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(now, Ordering::SeqCst);
                    order.lock().unwrap().push(task.id.to_string());
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    TaskStatus::Succeeded
                }
            },
        )
        .await;
        assert!(out.tasks.values().all(|t| t.status == TaskStatus::Succeeded));
        assert_eq!(max_active.load(Ordering::SeqCst), 2);
        let order = order.lock().unwrap();
        assert_eq!(order.last().unwrap(), "c");
    }

    #[tokio::test]
    async fn resource_capacity_serializes_heavy_tasks() {
        let mut graph = TaskGraph::new();
        for id in ["a", "b", "c"] {
            graph
                .add_task(task(
                    id,
                    &[],
                    &[],
                    vec![ResourceRequirement { key: "build".into(), units: 1, access: ResourceAccess::Exclusive }],
                ))
                .unwrap();
        }
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let (active_c, max_c) = (active.clone(), max_active.clone());
        let mut resources: HashMap<String, usize> = HashMap::new();
        resources.insert("build".into(), 1);
        let out = run_graph(
            graph,
            SchedulerConfig { max_concurrent: 3, resources },
            move |_task| {
                let active = active_c.clone();
                let max_active = max_c.clone();
                async move {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    TaskStatus::Succeeded
                }
            },
        )
        .await;
        assert_eq!(max_active.load(Ordering::SeqCst), 1);
        assert!(out.tasks.values().all(|t| t.status == TaskStatus::Succeeded));
    }

    #[tokio::test]
    async fn file_ownership_blocks_overlapping_writers_until_release() {
        let mut graph = TaskGraph::new();
        graph.add_task(task("a", &[], &["src/shared/**"], vec![])).unwrap();
        graph.add_task(task("b", &[], &["src/shared/*.rs"], vec![])).unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let max_active = Arc::new(AtomicUsize::new(0));
        let (active_c, max_c) = (active.clone(), max_active.clone());
        let out = run_graph(
            graph,
            SchedulerConfig { max_concurrent: 2, resources: HashMap::new() },
            move |_task| {
                let active = active_c.clone();
                let max_active = max_c.clone();
                async move {
                    let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(now, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    active.fetch_sub(1, Ordering::SeqCst);
                    TaskStatus::Succeeded
                }
            },
        )
        .await;
        assert_eq!(max_active.load(Ordering::SeqCst), 1);
        assert!(out.tasks.values().all(|t| t.status == TaskStatus::Succeeded));
    }

    #[tokio::test]
    async fn impossible_resource_marks_task_blocked_and_fails_dependents() {
        let mut graph = TaskGraph::new();
        graph
            .add_task(task(
                "a",
                &[],
                &[],
                vec![ResourceRequirement { key: "gpu".into(), units: 2, access: ResourceAccess::Exclusive }],
            ))
            .unwrap();
        graph.add_task(task("b", &["a"], &[], vec![])).unwrap();
        let out = run_graph(
            graph,
            SchedulerConfig { max_concurrent: 2, resources: HashMap::new() },
            |_task| async { TaskStatus::Succeeded },
        )
        .await;
        assert_eq!(out.tasks[&TaskId::from("a")].status, TaskStatus::Blocked);
        assert_eq!(out.tasks[&TaskId::from("b")].status, TaskStatus::Blocked);
    }

    #[test]
    fn glob_and_overlap_matching() {
        assert!(path_matches("src/a/**", "src/a/lib.rs"));
        assert!(!path_matches("src/a/**", "src/b/lib.rs"));
        assert!(patterns_overlap("src/a/**", "src/a/lib.rs"));
        assert!(!patterns_overlap("src/a/**", "src/b/**"));
    }
}


/// Add a Verification node per write-scoped implementation task; verification runs
/// as an independently scheduled node, not inside the agent invocation.
pub fn expand_with_verification(mut graph: TaskGraph, level: VerificationLevel) -> TaskGraph {
    let tasks: Vec<Task> = graph.tasks.values().cloned().collect();
    for t in tasks {
        if t.kind != TaskKind::Implement || t.scope.write.is_empty() || t.profile == "verification" {
            continue;
        }
        let verify_id = format!("{}-verify", t.id);
        if graph.tasks.contains_key(&TaskId::from(verify_id.as_str())) {
            continue;
        }
        let mut verify = t.clone();
        verify.id = TaskId::from(verify_id.as_str());
        verify.objective = format!("Verify changes of task {}", t.id);
        verify.kind = TaskKind::Verify;
        verify.profile = "verification".into();
        verify.skills = vec![format!("verify:{}", level.as_str())];
        verify.dependencies = vec![t.id.clone()];
        verify.scope.write.clear();
        verify.resources.clear();
        let _ = graph.add_task(verify);
    }
    graph
}

#[cfg(test)]
mod verification_tests {
    use super::*;
    #[test]
    fn adds_verification_nodes_depending_on_tasks() {
        let mut graph = TaskGraph::new();
        let mut t = Task {
            id: TaskId::from("impl-a"), run_id: RunId::from("r"), objective: "impl".into(),
            kind: TaskKind::Implement, status: TaskStatus::Pending, dependencies: vec![],
            profile: "worker".into(), skills: vec![], scope: FileScope { write: vec!["src/a.rs".into()], ..FileScope::default() },
            isolation: "shared".into(), risk: RiskLevel::Low, acceptance: vec![], resources: vec![], revision: 0,
        };
        graph.add_task(t.clone()).unwrap();
        t.id = TaskId::from("impl-b");
        t.scope.write = vec!["src/b.rs".into()];
        graph.add_task(t).unwrap();
        let expanded = expand_with_verification(graph, VerificationLevel::L2);
        assert_eq!(expanded.tasks.len(), 4);
        let v = expanded.tasks.get(&TaskId::from("impl-a-verify")).unwrap();
        assert_eq!(v.kind, TaskKind::Verify);
        assert_eq!(v.dependencies, vec![TaskId::from("impl-a")]);
        assert!(v.scope.write.is_empty());
    }
}
