use super::{build_run_report, RunReport};
use forge_domain::ObservabilityStore;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ToolUsageRow {
    pub name: String,
    pub calls: usize,
    pub failures: usize,
    pub total_ms: u64,
    pub max_ms: u64,
    pub avg_ms: u64,
    pub total_result_chars: usize,
    pub deduplicated: usize,
}

pub fn tool_usage(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<Vec<ToolUsageRow>, String> {
    let calls = storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let mut rows: BTreeMap<String, ToolUsageRow> = BTreeMap::new();
    for call in &calls {
        let row = rows.entry(call.name.clone()).or_insert_with(|| ToolUsageRow { name: call.name.clone(), ..Default::default() });
        row.calls += 1;
        if !call.success {
            row.failures += 1;
        }
        let duration = call.duration_ms.max(0) as u64;
        row.total_ms += duration;
        row.max_ms = row.max_ms.max(duration);
        row.total_result_chars += call.result_json.chars().count();
        let dedup = serde_json::from_str::<serde_json::Value>(&call.result_json)
            .ok()
            .and_then(|v| v.pointer("/metadata/deduplicated").and_then(|d| d.as_bool()))
            .unwrap_or(false);
        if dedup {
            row.deduplicated += 1;
        }
    }
    let mut out: Vec<ToolUsageRow> = rows.into_values().collect();
    for row in &mut out {
        row.avg_ms = if row.calls == 0 { 0 } else { row.total_ms / row.calls as u64 };
    }
    out.sort_by(|a, b| b.total_ms.cmp(&a.total_ms).then_with(|| a.name.cmp(&b.name)));
    Ok(out)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TaskPerformance {
    pub task_id: String,
    pub status: Option<String>,
    pub wall_ms: u64,
    pub model_ms: u64,
    pub tool_ms: u64,
    pub verification_ms: u64,
    pub requests: usize,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub resource_wait_ms: u64,
    pub tool_calls: usize,
    pub failed_tool_calls: usize,
    pub edits: usize,
    pub files_read: usize,
    pub duplicate_reads: usize,
    pub spans: usize,
}

fn session_task_id(session_id: &str) -> Option<String> {
    session_id.strip_prefix("task-").filter(|s| !s.is_empty()).map(|s| s.to_string())
}

pub fn task_performance(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<Vec<TaskPerformance>, String> {
    let statuses = storage.list_task_ids_by_status(run_id).map_err(|e| e.to_string())?;
    let spans = storage.list_spans(run_id).map_err(|e| e.to_string())?;
    let calls = storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let mut map: BTreeMap<String, TaskPerformance> = BTreeMap::new();
    for (id, status) in statuses {
        map.insert(id.clone(), TaskPerformance { task_id: id, status: Some(status), ..Default::default() });
    }
    let mut span_bounds: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    for span in &spans {
        let Some(task_id) = &span.task_id else { continue };
        let entry = map.entry(task_id.clone()).or_insert_with(|| TaskPerformance { task_id: task_id.clone(), ..Default::default() });
        entry.spans += 1;
        let start = span.started_at_ms;
        let end = span.finished_at_ms.unwrap_or(start);
        let duration = end.saturating_sub(start);
        let bounds = span_bounds.entry(task_id.clone()).or_insert((start, end));
        bounds.0 = bounds.0.min(start);
        bounds.1 = bounds.1.max(end);
        if span.kind == "model_inference" {
            entry.model_ms += duration;
            entry.requests += 1;
            let attrs: serde_json::Value = serde_json::from_str(&span.attributes_json).unwrap_or_default();
            entry.input_tokens += attrs.get("inputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
            entry.output_tokens += attrs.get("outputTokens").and_then(|v| v.as_u64()).unwrap_or(0);
            entry.cache_read_tokens += attrs.get("cacheReadTokens").and_then(|v| v.as_u64()).unwrap_or(0);
        } else {
            entry.tool_ms += duration;
            if span.kind == "verification" {
                entry.verification_ms += duration;
            }
        }
    }
    for (task_id, (start, end)) in span_bounds {
        if let Some(entry) = map.get_mut(&task_id) {
            entry.wall_ms = end.saturating_sub(start);
        }
    }
    let mut read_seen: BTreeMap<String, HashSet<String>> = BTreeMap::new();
    for call in &calls {
        let Some(task_id) = session_task_id(&call.session_id) else { continue };
        let entry = map.entry(task_id.clone()).or_insert_with(|| TaskPerformance { task_id: task_id.clone(), ..Default::default() });
        entry.tool_calls += 1;
        if !call.success {
            entry.failed_tool_calls += 1;
        }
        if matches!(call.name.as_str(), "write_file" | "edit_file") && call.success {
            entry.edits += 1;
        }
        if call.name == "run_command" {
            let wait = serde_json::from_str::<serde_json::Value>(&call.result_json)
                .ok()
                .and_then(|v| v.pointer("/metadata/resource_wait_ms").and_then(|w| w.as_u64()))
                .unwrap_or(0);
            entry.resource_wait_ms += wait;
        }
        if call.name == "read_file" {
            let args: serde_json::Value = serde_json::from_str(&call.arguments_json).unwrap_or_default();
            let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let hash = serde_json::from_str::<serde_json::Value>(&call.result_json)
                .ok()
                .and_then(|v| v.pointer("/metadata/sha256").and_then(|h| h.as_str()).map(|s| s.to_string()))
                .unwrap_or_default();
            let seen = read_seen.entry(task_id.clone()).or_default();
            entry.files_read += 1;
            if !seen.insert(format!("{path}:{hash}")) {
                entry.duplicate_reads += 1;
            }
        }
    }
    Ok(map.into_values().collect())
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct CriticalPathReport {
    pub run_id: String,
    pub node_count: usize,
    pub edge_count: usize,
    pub depth: usize,
    pub dag_depth: usize,
    pub critical_path: Vec<String>,
    pub estimated_total_ms: u64,
}

pub fn critical_path_report(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<CriticalPathReport, String> {
    let statuses = storage.list_task_ids_by_status(run_id).map_err(|e| e.to_string())?;
    let deps = storage.list_task_dependencies(run_id).map_err(|e| e.to_string())?;
    let per_task = task_performance(storage, run_id).map_err(|e| e.to_string())?;
    let durations: BTreeMap<String, u64> = per_task.iter().map(|t| (t.task_id.clone(), t.wall_ms.max(1))).collect();
    let mut nodes: Vec<String> = statuses.into_iter().map(|(id, _)| id).collect();
    nodes.sort();
    let mut indegree: BTreeMap<String, usize> = nodes.iter().map(|id| (id.clone(), 0)).collect();
    let mut children: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut parents: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (task, dependency) in &deps {
        if !indegree.contains_key(task) || !indegree.contains_key(dependency) {
            continue;
        }
        children.entry(dependency.clone()).or_default().push(task.clone());
        parents.entry(task.clone()).or_default().push(dependency.clone());
        *indegree.get_mut(task).unwrap() += 1;
    }
    let mut queue: std::collections::VecDeque<String> = indegree.iter().filter(|(_, d)| **d == 0).map(|(id, _)| id.clone()).collect();
    let mut topo = Vec::new();
    while let Some(id) = queue.pop_front() {
        topo.push(id.clone());
        if let Some(kids) = children.get(&id) {
            for kid in kids {
                let deg = indegree.get_mut(kid).unwrap();
                *deg -= 1;
                if *deg == 0 {
                    queue.push_back(kid.clone());
                }
            }
        }
    }
    let dag_depth = {
        let mut height: BTreeMap<String, usize> = BTreeMap::new();
        let mut best = 0;
        for id in &topo {
            let value = parents.get(id).and_then(|ps| ps.iter().filter_map(|p| height.get(p)).max().copied()).unwrap_or(0) + 1;
            height.insert(id.clone(), value);
            best = best.max(value);
        }
        best
    };
    let mut dist: BTreeMap<String, u64> = BTreeMap::new();
    let mut prev: BTreeMap<String, Option<String>> = BTreeMap::new();
    let mut best_end: Option<(String, u64)> = None;
    for id in &topo {
        let own = durations.get(id).copied().unwrap_or(1);
        let (parent_best, parent_id) = parents
            .get(id)
            .and_then(|ps| ps.iter().filter_map(|p| dist.get(p).map(|d| (*d, p.clone()))).max_by_key(|(d, _)| *d))
            .map(|(d, p)| (d, Some(p)))
            .unwrap_or((0, None));
        let value = own + parent_best;
        dist.insert(id.clone(), value);
        prev.insert(id.clone(), parent_id);
        if best_end.as_ref().map(|(_, v)| value > *v).unwrap_or(true) {
            best_end = Some((id.clone(), value));
        }
    }
    let mut path = Vec::new();
    let mut cursor = best_end.as_ref().map(|(id, _)| id.clone());
    while let Some(id) = cursor {
        path.push(id.clone());
        cursor = prev.get(&id).cloned().flatten();
    }
    path.reverse();
    Ok(CriticalPathReport {
        run_id: run_id.to_string(),
        node_count: nodes.len(),
        edge_count: deps.len(),
        depth: path.len(),
        dag_depth,
        critical_path: path,
        estimated_total_ms: best_end.map(|(_, v)| v).unwrap_or(0),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WasteFinding {
    pub kind: String,
    pub severity: String,
    pub task_id: Option<String>,
    pub message: String,
    pub count: usize,
    pub estimated_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct WasteReport {
    pub run_id: String,
    pub findings: Vec<WasteFinding>,
    pub estimated_waste_ms: u64,
}

pub fn analyze_waste(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<WasteReport, String> {
    let calls = storage.list_tool_calls(run_id).map_err(|e| e.to_string())?;
    let spans = storage.list_spans(run_id).map_err(|e| e.to_string())?;
    let verification = storage.list_verification_results(run_id).map_err(|e| e.to_string())?;
    let mut findings: Vec<WasteFinding> = Vec::new();

    // duplicate reads (same path + hash)
    let mut reads: BTreeMap<String, (usize, u64, Option<String>, bool)> = BTreeMap::new();
    for call in calls.iter().filter(|c| c.name == "read_file") {
        let args: serde_json::Value = serde_json::from_str(&call.arguments_json).unwrap_or_default();
        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let result: serde_json::Value = serde_json::from_str(&call.result_json).unwrap_or_default();
        let hash = result.pointer("/metadata/sha256").and_then(|h| h.as_str()).unwrap_or("").to_string();
        let dedup = result.pointer("/metadata/deduplicated").and_then(|d| d.as_bool()).unwrap_or(false);
        let entry = reads.entry(format!("{path}:{hash}")).or_insert((0, 0, session_task_id(&call.session_id), dedup));
        entry.0 += 1;
        entry.1 += call.duration_ms.max(0) as u64;
        entry.3 = entry.3 || dedup;
    }
    for (key, (count, total_ms, task, dedup)) in reads {
        if count > 1 {
            let path = key.split(':').next().unwrap_or("").to_string();
            let avg = total_ms / count as u64;
            findings.push(WasteFinding {
                kind: "duplicate_read".into(),
                severity: if dedup { "low".into() } else { "medium".into() },
                task_id: task,
                message: format!("{path} read {} times ({} deduplicated); use inspect_file/read_ranges/query_json or reuse earlier content", count, if dedup { count - 1 } else { 0 }),
                count: count - 1,
                estimated_ms: avg * (count as u64 - 1),
            });
        }
    }

    // repeated commands and failure loops
    let mut commands: BTreeMap<String, (usize, usize, u64, Option<String>)> = BTreeMap::new();
    for call in calls.iter().filter(|c| c.name == "run_command") {
        let entry = commands.entry(call.arguments_json.clone()).or_insert((0, 0, 0, session_task_id(&call.session_id)));
        entry.0 += 1;
        if !call.success {
            entry.1 += 1;
        }
        entry.2 += call.duration_ms.max(0) as u64;
    }
    for (args_json, (count, failures, total_ms, task)) in commands {
        let args: serde_json::Value = serde_json::from_str(&args_json).unwrap_or_default();
        let program = args.get("program").and_then(|v| v.as_str()).unwrap_or("?");
        let arg_text = args.get("args").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|v| v.as_str()).collect::<Vec<_>>().join(" ")).unwrap_or_default();
        if failures >= 3 {
            findings.push(WasteFinding {
                kind: "repeated_failure_loop".into(),
                severity: "high".into(),
                task_id: task.clone(),
                message: format!("`{program} {arg_text}` failed {failures} times with identical arguments; change strategy instead of retrying"),
                count: failures,
                estimated_ms: total_ms,
            });
        } else if count >= 2 {
            let avg = total_ms / count as u64;
            findings.push(WasteFinding {
                kind: "repeated_command".into(),
                severity: "medium".into(),
                task_id: task,
                message: format!("`{program} {arg_text}` ran {count} times with identical arguments; reuse the previous result or cache it"),
                count: count - 1,
                estimated_ms: avg * (count as u64 - 1),
            });
        }
    }

    // duplicate code generation (same write_file content at multiple paths or repeated)
    let mut writes: BTreeMap<String, (Vec<String>, u64, Option<String>)> = BTreeMap::new();
    for call in calls.iter().filter(|c| c.name == "write_file" && c.success) {
        let args: serde_json::Value = serde_json::from_str(&call.arguments_json).unwrap_or_default();
        let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("");
        let path = args.get("path").and_then(|v| v.as_str()).unwrap_or("").to_string();
        if content.len() < 200 {
            continue;
        }
        let digest = blake3::hash(content.as_bytes()).to_hex().to_string();
        let entry = writes.entry(digest).or_insert((Vec::new(), 0, session_task_id(&call.session_id)));
        if !entry.0.contains(&path) {
            entry.0.push(path);
        }
        entry.1 += call.duration_ms.max(0) as u64;
    }
    for (_, (paths, total_ms, task)) in writes {
        if paths.len() > 1 {
            findings.push(WasteFinding {
                kind: "duplicate_code_generation".into(),
                severity: "high".into(),
                task_id: task,
                message: format!("identical file content (>=200 bytes) written to {} paths: {}; extract a shared helper or contract type", paths.len(), paths.join(", ")),
                count: paths.len() - 1,
                estimated_ms: total_ms / paths.len() as u64 * (paths.len() as u64 - 1),
            });
        }
    }
    let mut edits: BTreeMap<String, (usize, u64, Option<String>)> = BTreeMap::new();
    for call in calls.iter().filter(|c| c.name == "edit_file" && c.success) {
        let entry = edits.entry(call.arguments_json.clone()).or_insert((0, 0, session_task_id(&call.session_id)));
        entry.0 += 1;
        entry.1 += call.duration_ms.max(0) as u64;
    }
    for (_, (count, total_ms, task)) in edits {
        if count > 1 {
            findings.push(WasteFinding {
                kind: "repeated_edit_patch".into(),
                severity: "medium".into(),
                task_id: task,
                message: format!("identical edit patch applied {count} times; the first edit may only be contextual or the edit failed to stick"),
                count: count - 1,
                estimated_ms: total_ms / count as u64 * (count as u64 - 1),
            });
        }
    }

    // resource waits
    let mut resource_wait_ms = 0u64;
    let mut wait_count = 0usize;
    for call in calls.iter().filter(|c| c.name == "run_command") {
        let wait = serde_json::from_str::<serde_json::Value>(&call.result_json)
            .ok()
            .and_then(|v| v.pointer("/metadata/resource_wait_ms").and_then(|w| w.as_u64()))
            .unwrap_or(0);
        if wait > 0 {
            resource_wait_ms += wait;
            wait_count += 1;
        }
    }
    if resource_wait_ms > 0 {
        findings.push(WasteFinding {
            kind: "resource_wait".into(),
            severity: "low".into(),
            task_id: None,
            message: format!("{wait_count} command(s) waited {resource_wait_ms} ms for build/test resources; schedule critical-path work earlier or increase safe capacity"),
            count: wait_count,
            estimated_ms: resource_wait_ms,
        });
    }

    // repeated verification runs
    if verification.len() > 1 {
        let mut durations = 0u64;
        for (_, _, json) in &verification {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(json) {
                durations += value.get("duration_ms").and_then(|v| v.as_u64()).unwrap_or(0);
            }
        }
        findings.push(WasteFinding {
            kind: "verification_rerun".into(),
            severity: "low".into(),
            task_id: None,
            message: format!("verification executed {} times for this run; prefer incremental check-level caching and only re-verify affected checks", verification.len()),
            count: verification.len() - 1,
            estimated_ms: durations.saturating_sub(durations / verification.len() as u64),
        });
    }

    // no-edit exploration per task
    let mut task_models: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for span in &spans {
        if span.kind == "model_inference" {
            if let Some(task_id) = &span.task_id {
                let entry = task_models.entry(task_id.clone()).or_default();
                entry.0 += 1;
                entry.1 += span.finished_at_ms.unwrap_or(span.started_at_ms).saturating_sub(span.started_at_ms);
            }
        }
    }
    for (task_id, (requests, model_ms)) in task_models {
        if requests < 3 {
            continue;
        }
        let edits = calls
            .iter()
            .filter(|c| c.success && matches!(c.name.as_str(), "write_file" | "edit_file") && session_task_id(&c.session_id).as_deref() == Some(task_id.as_str()))
            .count();
        if edits == 0 {
            findings.push(WasteFinding {
                kind: "no_edit_exploration".into(),
                severity: "high".into(),
                task_id: Some(task_id.clone()),
                message: format!("task {task_id} made {requests} model requests with no successful file edit"),
                count: requests,
                estimated_ms: model_ms,
            });
        }
    }

    // oversized reads
    let mut oversized = 0usize;
    let mut oversized_ms = 0u64;
    for call in calls.iter().filter(|c| c.name == "read_file") {
        let capped = serde_json::from_str::<serde_json::Value>(&call.result_json)
            .ok()
            .and_then(|v| v.pointer("/metadata/charCapped").and_then(|v| v.as_bool()))
            .unwrap_or(false);
        if capped {
            oversized += 1;
            oversized_ms += call.duration_ms.max(0) as u64;
        }
    }
    if oversized > 0 {
        findings.push(WasteFinding {
            kind: "oversized_read".into(),
            severity: "low".into(),
            task_id: None,
            message: format!("{oversized} read_file call(s) hit the character cap; use query_json/read_ranges/read_symbols to keep context small"),
            count: oversized,
            estimated_ms: oversized_ms,
        });
    }

    findings.sort_by(|a, b| b.estimated_ms.cmp(&a.estimated_ms).then_with(|| a.kind.cmp(&b.kind)));
    let estimated_waste_ms = findings.iter().map(|f| f.estimated_ms).sum();
    Ok(WasteReport { run_id: run_id.to_string(), findings, estimated_waste_ms })
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RunProfile {
    pub report: RunReport,
    pub tasks: Vec<TaskPerformance>,
    pub tools: Vec<ToolUsageRow>,
    pub critical_path: CriticalPathReport,
    pub waste: WasteReport,
}

pub fn build_run_profile(
    storage: &dyn ObservabilityStore,
    run_id: &str,
) -> Result<RunProfile, String> {
    Ok(RunProfile {
        report: build_run_report(storage, run_id)?,
        tasks: task_performance(storage, run_id)?,
        tools: tool_usage(storage, run_id)?,
        critical_path: critical_path_report(storage, run_id)?,
        waste: analyze_waste(storage, run_id)?,
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RunComparison {
    pub run_a: String,
    pub run_b: String,
    pub wall_time_delta_ms: i64,
    pub model_requests_delta: i64,
    pub input_tokens_delta: i64,
    pub output_tokens_delta: i64,
    pub tool_calls_delta: i64,
    pub duplicate_reads_delta: i64,
    pub estimated_waste_delta_ms: i64,
    pub report_a: RunReport,
    pub report_b: RunReport,
    pub waste_a: WasteReport,
    pub waste_b: WasteReport,
}

/// Compare run `b` against baseline run `a` (delta = b - a; negative is improvement).
pub fn compare_runs(
    storage: &dyn ObservabilityStore,
    run_a: &str,
    run_b: &str,
) -> Result<RunComparison, String> {
    let report_a = build_run_report(storage, run_a)?;
    let report_b = build_run_report(storage, run_b)?;
    let waste_a = analyze_waste(storage, run_a)?;
    let waste_b = analyze_waste(storage, run_b)?;
    let delta = |a: u64, b: u64| b as i64 - a as i64;
    Ok(RunComparison {
        run_a: run_a.to_string(),
        run_b: run_b.to_string(),
        wall_time_delta_ms: delta(report_a.wall_time_ms, report_b.wall_time_ms),
        model_requests_delta: delta(report_a.model_requests as u64, report_b.model_requests as u64),
        input_tokens_delta: delta(report_a.total_input_tokens, report_b.total_input_tokens),
        output_tokens_delta: delta(report_a.total_output_tokens, report_b.total_output_tokens),
        tool_calls_delta: delta(report_a.tool_calls as u64, report_b.tool_calls as u64),
        duplicate_reads_delta: delta(report_a.duplicate_file_reads as u64, report_b.duplicate_file_reads as u64),
        estimated_waste_delta_ms: delta(waste_a.estimated_waste_ms, waste_b.estimated_waste_ms),
        report_a,
        report_b,
        waste_a,
        waste_b,
    })
}
