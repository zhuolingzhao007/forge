use std::collections::HashMap;
use serde_json::{json, Value};
use super::events::TaskCard;
use super::guard;
use super::scheduler;
use super::state::TaskState;

fn is_meta_task(kind: &str) -> bool {
    matches!(kind, "verify" | "audit" | "review" | "docs" | "spec")
}

/// Full plan-lint rule set (subset of PL001-PL013 that can be evaluated without an LLM).
/// Returns `{passed, errors: [{code, message, task?}], warnings: [...], infos: [...]}`.
pub fn lint_tasks(tasks: &[TaskState], locked: &[String]) -> Value {
    let live: Vec<&TaskState> = tasks.iter().filter(|t| t.status != "stale").collect();
    let cards: Vec<&TaskCard> = live.iter().map(|t| &t.card).collect();
    let mut errors: Vec<Value> = Vec::new();
    let mut warnings: Vec<Value> = Vec::new();
    let mut infos: Vec<Value> = Vec::new();

    let mut map: HashMap<&str, &TaskCard> = HashMap::new();
    for c in &cards {
        if c.id.trim().is_empty() {
            errors.push(json!({"code": "PL001", "message": "任务缺少 id"}));
        } else if map.insert(c.id.as_str(), c).is_some() {
            errors.push(json!({"code": "PL001", "task": c.id, "message": "任务 id 重复"}));
        }
    }
    for c in &cards {
        if c.objective.trim().is_empty() {
            errors.push(json!({"code": "PL001", "task": c.id, "message": "任务目标为空"}));
        }
        if c.verify_level == 0 || c.verify_level > 5 {
            errors.push(json!({"code": "PL001", "task": c.id, "message": "verifyLevel 超出 1-5"}));
        }
        if super::profiles::get(&c.profile).is_none() {
            errors.push(json!({"code": "PL001", "task": c.id, "message": format!("未知 profile: {}", c.profile)}));
        }
        for d in &c.depends_on {
            if !map.contains_key(d.as_str()) {
                errors.push(json!({"code": "PL001", "task": c.id, "message": format!("依赖不存在的任务: {d}")}));
            }
        }
    }
    // PL002 cycles
    let mut color: HashMap<&str, u8> = HashMap::new();
    fn visit<'a>(id: &'a str, map: &HashMap<&'a str, &'a TaskCard>, color: &mut HashMap<&'a str, u8>, errors: &mut Vec<Value>) {
        color.insert(id, 1);
        if let Some(c) = map.get(id) {
            for d in &c.depends_on {
                match color.get(d.as_str()).copied().unwrap_or(0) {
                    1 => errors.push(json!({"code": "PL002", "task": id, "message": format!("依赖环: {id} -> {d}")})),
                    0 => {
                        if let Some(dc) = map.get(d.as_str()) {
                            visit(&dc.id, map, color, errors);
                        }
                    }
                    _ => {}
                }
            }
        }
        color.insert(id, 2);
    }
    for c in &cards {
        if color.get(c.id.as_str()).copied().unwrap_or(0) == 0 {
            let id = map.get(c.id.as_str()).map(|x| x.id.as_str()).unwrap_or(c.id.as_str());
            visit(id, &map, &mut color, &mut errors);
        }
    }
    // PL006/PL007/PL009/PL010/PL011
    for c in &cards {
        for pat in &c.write_scope {
            if scheduler::pattern_hits_locked(pat, locked) {
                errors.push(json!({"code": "PL006", "task": c.id, "message": format!("写范围命中锁定路径: {pat}")}));
            }
        }
        if c.risk == "high" && c.verify_level < 3 {
            errors.push(json!({"code": "PL007", "task": c.id, "message": "高风险任务 verifyLevel 必须 >= 3"}));
        }
        if !is_meta_task(&c.kind) && c.write_scope.is_empty() {
            errors.push(json!({"code": "PL009", "task": c.id, "message": "任务缺少 write_scope"}));
        }
        let est_tokens = c.est.get("tokens").and_then(|v| v.as_i64()).unwrap_or(0);
        if est_tokens > 300_000 {
            warnings.push(json!({"code": "PL010", "task": c.id, "message": format!("任务过大（估算 tokens={est_tokens}）")}));
        }
        if c.ac_ids.is_empty() && !is_meta_task(&c.kind) {
            warnings.push(json!({"code": "PL011", "task": c.id, "message": "任务未映射任何 AC"}));
        }
    }
    // PL005 independent tasks with overlapping write scope
    for i in 0..cards.len() {
        for j in (i + 1)..cards.len() {
            let a = cards[i];
            let b = cards[j];
            if a.id == b.id {
                continue;
            }
            if scheduler::depends_on_transitively(&a.id, &b.id, &map) || scheduler::depends_on_transitively(&b.id, &a.id, &map) {
                continue;
            }
            if guard::scopes_overlap(&a.write_scope, &b.write_scope) {
                errors.push(json!({"code": "PL005", "task": a.id, "message": format!("无依赖任务 {} 与 {} 的写范围重叠", a.id, b.id)}));
            }
        }
    }
    // PL012 info: longest dependency chain
    let longest = cards.iter().map(|c| chain_len(c.id.as_str(), &map, &mut HashMap::new())).max().unwrap_or(0);
    if cards.len() > 3 && longest > cards.len() / 2 {
        infos.push(json!({"code": "PL012", "message": format!("关键路径占比较高（{longest}/{}），并行度低", cards.len())}));
    }
    json!({
        "passed": errors.is_empty(),
        "errors": errors,
        "warnings": warnings,
        "infos": infos,
    })
}

fn chain_len<'a>(id: &'a str, map: &HashMap<&'a str, &'a TaskCard>, memo: &mut HashMap<&'a str, usize>) -> usize {
    if let Some(v) = memo.get(id) {
        return *v;
    }
    let v = map.get(id).map(|c| {
        1 + c.depends_on.iter().map(|d| chain_len(d.as_str(), map, memo)).max().unwrap_or(0)
    }).unwrap_or(1);
    memo.insert(id, v);
    v
}
