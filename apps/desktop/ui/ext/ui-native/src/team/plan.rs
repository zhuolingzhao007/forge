use super::*;


// ---------------------------------------------------------------------------
// Plan model
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub(crate) struct PlanTaskSpec {
    pub(crate) local_id: String,
    pub(crate) objective: String,
    pub(crate) depends_on: Vec<String>,
    pub(crate) skills: Vec<String>,
    pub(crate) kind: String,
    pub(crate) write_scope: Vec<String>,
    pub(crate) resources: Vec<String>,
    pub(crate) isolation: String,
    pub(crate) acceptance_ids: Vec<String>,
    pub(crate) agent: Option<String>,
    pub(crate) consumes: Vec<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct PlanSpec {
    pub(crate) objective: String,
    pub(crate) acceptance_criteria: Vec<(String, String)>,
    pub(crate) contracts: Vec<forge_intelligence::PlanContract>,
    pub(crate) tasks: Vec<PlanTaskSpec>,
}

/// Unified team workspace isolation: `layerfs` (default, replaces git worktree)
/// or explicit `shared`; legacy `worktree` plans route through LayerFS.
pub(crate) fn normalize_isolation(raw: &str) -> Result<String, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "layerfs" | "layer-fs" | "worktree" => Ok("layerfs".into()),
        "shared" => Ok("shared".into()),
        other => Err(format!("不支持的 isolation: {other}（可选 layerfs 或 shared）")),
    }
}

pub(crate) fn string_list(item: &Value, keys: &[&str]) -> Vec<String> {
    for key in keys {
        if let Some(arr) = item.get(*key).and_then(|v| v.as_array()) {
            return arr
                .iter()
                .filter_map(|x| x.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
    }
    Vec::new()
}

pub(crate) fn parse_plan(value: &Value) -> Result<PlanSpec, String> {
    if !value.is_object() {
        return Err("计划必须是 JSON 对象".into());
    }
    let objective = value.get("objective").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut acceptance_criteria = Vec::new();
    if let Some(arr) = value
        .get("acceptanceCriteria")
        .or_else(|| value.get("acceptance_criteria"))
        .and_then(|v| v.as_array())
    {
        for item in arr {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            let desc = item.get("description").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if !id.is_empty() && !desc.is_empty() {
                acceptance_criteria.push((id, desc));
            }
        }
    }
    let tasks_raw = value
        .get("tasks")
        .and_then(|v| v.as_array())
        .ok_or("计划缺少 tasks 数组")?;
    let contracts: Vec<forge_intelligence::PlanContract> = value
        .get("contracts")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let id = item.get("id").and_then(|v| v.as_str())?.trim().to_string();
                    if id.is_empty() {
                        return None;
                    }
                    Some(forge_intelligence::PlanContract {
                        id,
                        owner: item
                            .get("owner")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        version: item
                            .get("version")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                        paths: string_list(item, &["paths"]),
                        frozen: item.get("frozen").and_then(|v| v.as_bool()).unwrap_or(false),
                        consumers: string_list(item, &["consumers"]),
                        description: item
                            .get("description")
                            .and_then(|v| v.as_str())
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    for contract in &contracts {
        for path in &contract.paths {
            if path.starts_with('/') || path.split('/').any(|s| s == "..") {
                return Err(format!("契约 {} 的路径不安全: {path}", contract.id));
            }
        }
    }
    if tasks_raw.is_empty() {
        return Err("计划至少需要一个任务".into());
    }
    let mut tasks: Vec<PlanTaskSpec> = Vec::new();
    let mut ids: HashSet<String> = HashSet::new();
    for (idx, item) in tasks_raw.iter().enumerate() {
        let local_id = item
            .get("id")
            .or_else(|| item.get("localId"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if local_id.is_empty() {
            return Err(format!("第 {} 个任务缺少 id", idx + 1));
        }
        if !ids.insert(local_id.clone()) {
            return Err(format!("任务 id 重复: {local_id}"));
        }
        let objective = item.get("objective").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
        if objective.is_empty() {
            return Err(format!("任务 {local_id} 缺少 objective"));
        }
        let depends_on = string_list(item, &["dependsOn", "depends_on"]);
        let skills = string_list(item, &["skills"]);
        let kind = item
            .get("kind")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "implement".into());
        let write_scope = string_list(item, &["writeScope", "write_scope"]);
        for scope in &write_scope {
            if scope.starts_with('/') || scope.split('/').any(|s| s == "..") {
                return Err(format!("任务 {local_id} 的写入范围不安全: {scope}"));
            }
        }
        let resources = string_list(item, &["resources"]);
        let raw_isolation = item.get("isolation").and_then(|v| v.as_str()).unwrap_or("layerfs");
        let isolation = normalize_isolation(raw_isolation)
            .map_err(|err| format!("任务 {local_id}: {err}"))?;
        let acceptance_ids = string_list(item, &["acceptanceIds", "acceptance_ids"]);
        let agent = item
            .get("agent")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty() && !matches!(*s, "auto" | "default"))
            .map(str::to_string);
        let consumes = string_list(item, &["consumes"]);
        tasks.push(PlanTaskSpec {
            local_id,
            objective,
            depends_on,
            skills,
            kind,
            write_scope,
            resources,
            isolation,
            acceptance_ids,
            agent,
            consumes,
        });
    }
    for task in &tasks {
        for dep in &task.depends_on {
            if dep == &task.local_id {
                return Err(format!("任务 {} 不能依赖自己", task.local_id));
            }
            if !ids.contains(dep) {
                return Err(format!("任务 {} 依赖了不存在的任务 {dep}", task.local_id));
            }
        }
    }
    // Kahn's algorithm over local ids.
    let mut indegree: HashMap<&str, usize> =
        tasks.iter().map(|t| (t.local_id.as_str(), t.depends_on.len())).collect();
    let mut children: HashMap<&str, Vec<&str>> = HashMap::new();
    for task in &tasks {
        for dep in &task.depends_on {
            children.entry(dep.as_str()).or_default().push(task.local_id.as_str());
        }
    }
    let mut queue: Vec<&str> = indegree.iter().filter(|(_, d)| **d == 0).map(|(k, _)| *k).collect();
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
    if visited != tasks.len() {
        return Err("任务依赖存在循环".into());
    }
    // Acceptance criteria are a plan contract: every criterion must map to a task,
    // and tasks may only reference declared criteria.
    let criteria_ids: HashSet<&str> = acceptance_criteria.iter().map(|(id, _)| id.as_str()).collect();
    let mut referenced: HashSet<&str> = HashSet::new();
    for task in &tasks {
        for aid in &task.acceptance_ids {
            if !criteria_ids.contains(aid.as_str()) {
                return Err(format!("任务 {} 引用了不存在的验收标准 {aid}", task.local_id));
            }
            referenced.insert(aid.as_str());
        }
    }
    for (id, _) in &acceptance_criteria {
        if !referenced.contains(id.as_str()) {
            return Err(format!("验收标准 {id} 没有分配给任何任务"));
        }
    }
    let contract_ids: HashSet<&str> = contracts.iter().map(|c| c.id.as_str()).collect();
    for task in &tasks {
        for cid in &task.consumes {
            if !contract_ids.contains(cid.as_str()) {
                return Err(format!("任务 {} 消费了不存在的契约 {cid}", task.local_id));
            }
        }
    }
    Ok(PlanSpec { objective, acceptance_criteria, contracts, tasks })
}

/// Validates contracts/consumes and builds the shared contract registry.
pub(crate) fn prepare_contracts(
    spec: &PlanSpec,
) -> Result<forge_intelligence::ContractRegistry, String> {
    let mut contracts = spec.contracts.clone();
    for task in &spec.tasks {
        for cid in &task.consumes {
            let Some(contract) = contracts.iter_mut().find(|c| &c.id == cid) else {
                return Err(format!("任务 {} 消费了不存在的契约 {cid}", task.local_id));
            };
            if !contract.consumers.contains(&task.local_id) {
                contract.consumers.push(task.local_id.clone());
            }
        }
    }
    for contract in &contracts {
        if let Some(owner) = &contract.owner {
            if !spec.tasks.iter().any(|t| &t.local_id == owner) {
                return Err(format!("契约 {} 的 owner 任务 {} 不存在", contract.id, owner));
            }
        }
    }
    forge_intelligence::ContractRegistry::from_plan(&contracts)
        .map_err(|errs| format!("契约校验失败: {}", errs.join("; ")))
}

/// Task dependencies including implicit owner dependencies for non-frozen contracts.
pub(crate) fn task_dependencies_with_contracts(
    task: &PlanTaskSpec,
    registry: &forge_intelligence::ContractRegistry,
) -> Result<Vec<String>, String> {
    let mut deps = task.depends_on.clone();
    for cid in &task.consumes {
        let Some(contract) = registry.get(cid) else {
            return Err(format!("任务 {} 消费了不存在的契约 {cid}", task.local_id));
        };
        if contract.contract.frozen {
            continue;
        }
        match &contract.contract.owner {
            Some(owner) if owner == &task.local_id => {
                return Err(format!("任务 {} 不能消费自己拥有的非冻结契约 {cid}", task.local_id));
            }
            Some(owner) => {
                if !deps.contains(owner) {
                    deps.push(owner.clone());
                }
            }
            None => return Err(format!("任务 {} 消费的非冻结契约 {cid} 没有 owner", task.local_id)),
        }
    }
    Ok(deps)
}

pub(crate) fn contract_lines_for_task(
    registry: &forge_intelligence::ContractRegistry,
    task_id: &str,
) -> Vec<String> {
    registry
        .contracts_for_task(task_id)
        .iter()
        .map(|c| {
            format!(
                "{} {} (owner={}, ready={}, paths={}){}",
                c.contract.id,
                c.contract.version.clone().unwrap_or_default(),
                c.contract.owner.clone().unwrap_or_else(|| "-".into()),
                c.ready,
                c.contract.paths.join(","),
                c.contract.description.as_ref().map(|d| format!(" — {d}")).unwrap_or_default()
            )
        })
        .collect()
}

pub(crate) fn owned_contract_ids(
    registry: &forge_intelligence::ContractRegistry,
    task_id: &str,
) -> Vec<String> {
    registry
        .contracts_for_task(task_id)
        .iter()
        .filter(|c| c.contract.owner.as_deref() == Some(task_id))
        .map(|c| c.contract.id.clone())
        .collect()
}

/// A worker's `submit_result` with blocked/failed overrides a clean completion.
pub(crate) fn apply_submitted_outcome(status: TaskStatus, submitted: Option<&str>) -> TaskStatus {
    if status != TaskStatus::Succeeded {
        return status;
    }
    match submitted {
        Some("blocked") => TaskStatus::Blocked,
        Some("failed") => TaskStatus::Failed,
        _ => status,
    }
}

/// An implement task with a write scope must actually change a file.
pub(crate) fn completed_without_edits(task: &Task, edit_calls: u32) -> bool {
    task.kind == TaskKind::Implement && !task.scope.write.is_empty() && edit_calls == 0
}

pub(crate) fn attempt_status_for(outcome: TaskStatus) -> forge_domain::AttemptStatus {
    match outcome {
        TaskStatus::Succeeded => forge_domain::AttemptStatus::Succeeded,
        TaskStatus::Cancelled | TaskStatus::Cancelling => forge_domain::AttemptStatus::Cancelled,
        TaskStatus::Failed | TaskStatus::Blocked => forge_domain::AttemptStatus::Failed,
        _ => forge_domain::AttemptStatus::Inconclusive,
    }
}

/// Worker session affinity: worktree tasks never share sessions; shared tasks reuse
/// sessions within the same agent preset and model.
pub(crate) fn worker_affinity(
    has_worktree: bool,
    task_id: &str,
    agent_id: Option<&str>,
    model_key: &str,
) -> String {
    if has_worktree {
        format!("layerfs:{task_id}")
    } else if let Some(agent) = agent_id {
        format!("agent:{agent}:{model_key}")
    } else {
        format!("shared:{model_key}")
    }
}

/// Acceptance criteria mapped to a task as `id: description` lines.
pub(crate) fn acceptance_for_task(spec: &PlanSpec, task: &PlanTaskSpec) -> Vec<String> {
    task.acceptance_ids
        .iter()
        .filter_map(|id| {
            spec.acceptance_criteria
                .iter()
                .find(|(cid, _)| cid == id)
                .map(|(cid, desc)| format!("{cid}: {desc}"))
        })
        .collect()
}

pub(crate) fn plan_to_value(spec: &PlanSpec) -> Value {
    json!({
        "objective": spec.objective,
        "acceptanceCriteria": spec.acceptance_criteria.iter().map(|(id, d)| json!({"id": id, "description": d})).collect::<Vec<_>>(),
        "contracts": spec.contracts,
        "tasks": spec.tasks.iter().map(|t| json!({
            "id": t.local_id,
            "objective": t.objective,
            "dependsOn": t.depends_on,
            "skills": t.skills,
            "kind": t.kind,
            "writeScope": t.write_scope,
            "resources": t.resources,
            "isolation": t.isolation,
            "acceptanceIds": t.acceptance_ids,
            "agent": t.agent,
            "consumes": t.consumes,
        })).collect::<Vec<_>>(),
    })
}

/// Resolves per-task `agent` references against the active agent registry.
pub(crate) fn resolve_plan_agents(
    forge: &Forge,
    spec: &PlanSpec,
) -> Result<HashMap<String, forge_domain::AgentRevision>, String> {
    let registry = forge.agents();
    let mut resolved = HashMap::new();
    for task in &spec.tasks {
        let Some(raw) = &task.agent else { continue };
        let def = registry
            .get(raw)
            .map_err(|e| format!("任务 {} 的 agent 无效: {e}", task.local_id))?;
        if def.status == forge_domain::AgentDefinitionStatus::Archived {
            return Err(format!("任务 {} 的 agent 已归档: {}", task.local_id, def.id));
        }
        let revision = registry
            .revision(def.id.as_str(), def.active_revision)
            .map_err(|e| e.to_string())?;
        resolved.insert(task.local_id.clone(), revision);
    }
    Ok(resolved)
}

pub(crate) fn build_team_model_router(
    config: &forge_environment::ProjectConfig,
    default_model: Option<&(String, String)>,
    data_dir: &Path,
) -> forge_intelligence::ModelRouter {
    let mut router = forge_intelligence::ModelRouter::load(&data_dir.join("model-stats.json"));
    let mut candidates: Vec<forge_intelligence::ModelCandidate> = config
        .models
        .iter()
        .filter_map(|m| {
            Some(forge_intelligence::ModelCandidate {
                tier: forge_intelligence::ModelTier::parse(&m.tier)?,
                provider: m.provider.clone(),
                id: m.model.clone(),
            })
        })
        .collect();
    if candidates.is_empty() {
        if let Some((provider, id)) = default_model {
            candidates.push(forge_intelligence::ModelCandidate {
                tier: forge_intelligence::ModelTier::Standard,
                provider: provider.clone(),
                id: id.clone(),
            });
        }
    }
    router.candidates = candidates;
    router
}

/// Explicit composer model wins; otherwise the task agent's model policy, then the
/// configured model-router tier for the task kind.
pub(crate) fn resolve_task_model(
    explicit: Option<&(String, String)>,
    agent: Option<&forge_domain::AgentRevision>,
    kind: &str,
    router: &forge_intelligence::ModelRouter,
) -> Option<(String, String)> {
    if let Some(model) = explicit {
        return Some(model.clone());
    }
    if let Some(rev) = agent {
        if let (Some(provider), Some(model)) = (&rev.model_policy.provider, &rev.model_policy.model) {
            if !provider.trim().is_empty()
                && !model.trim().is_empty()
                && provider != "auto"
                && model != "auto"
            {
                return Some((provider.clone(), model.clone()));
            }
        }
    }
    let tier = forge_intelligence::ModelRouter::tier_for_kind(kind);
    router.choose(tier).map(|candidate| (candidate.provider, candidate.id))
}

pub(crate) fn parse_task_kind(raw: &str) -> TaskKind {
    match raw.to_ascii_lowercase().as_str() {
        "explore" => TaskKind::Explore,
        "analyze" => TaskKind::Analyze,
        "specify" => TaskKind::Specify,
        "design" => TaskKind::Design,
        "implement" => TaskKind::Implement,
        "test" => TaskKind::Test,
        "verify" => TaskKind::Verify,
        "review" => TaskKind::Review,
        "integrate" => TaskKind::Integrate,
        "audit" => TaskKind::Audit,
        _ => TaskKind::Custom,
    }
}

pub(crate) fn sanitize_local_id(raw: &str) -> String {
    raw.chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect::<String>()
        .trim_matches('-')
        .to_string()
}

pub(crate) fn internal_task_id(run_id: &str, local_id: &str, index: usize, used: &mut HashSet<String>) -> String {
    let prefix: String = run_id.chars().take(8).collect();
    let base = sanitize_local_id(local_id);
    let base = if base.is_empty() { format!("task{index}") } else { base };
    let mut candidate = format!("team-{prefix}-{base}");
    let mut n = 1usize;
    while !used.insert(candidate.clone()) {
        candidate = format!("team-{prefix}-{base}-{n}");
        n += 1;
    }
    candidate
}

pub(crate) fn parse_model_param(params: &Value) -> Option<(String, String)> {
    params.get("model").and_then(|m| {
        let provider = m.get("provider")?.as_str()?.to_string();
        let id = m.get("id")?.as_str()?.to_string();
        Some((provider, id))
    })
}

// ---------------------------------------------------------------------------
// Live team state
// ---------------------------------------------------------------------------

