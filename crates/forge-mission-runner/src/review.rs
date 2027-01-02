//! Unified read-only review gate execution (`architect_review` and `redteam`).
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use forge_application::Forge;
use forge_mission::decide::Command;
use forge_mission::events::{AttackReport, RedteamReport};
use forge_mission::judge::{required_checks, ReviewEscalation, ReviewFinding, ReviewInput};
use forge_mission::redteam;
use forge_mission::service::MissionService;
use forge_mission::state::STATUS_RUNNING;
use forge_tools::{SandboxTier, SessionToolRouter, ToolGateway, WritePolicy};
use serde_json::Value;

use crate::runtime::{record_usage_span, run_prompt_turn, LoopControl, SessionSpec};
use crate::{event_field, summarize_tool_detail, RunnerHooks};
pub fn readonly_tools() -> Vec<String> {
    forge_tools::readonly_mission_tool_names()
}

struct GatewayLease {
    router: Arc<SessionToolRouter>,
    session_id: String,
    gateway: Arc<ToolGateway>,
}

impl Drop for GatewayLease {
    fn drop(&mut self) {
        self.router.unregister_if(&self.session_id, &self.gateway);
    }
}

fn json_object_slice(text: &str) -> Result<&str, String> {
    let trimmed = text.trim();
    let start = trimmed
        .find('{')
        .ok_or_else(|| format!("reviewer returned no JSON: {}", trimmed.chars().take(120).collect::<String>()))?;
    let end = trimmed
        .rfind('}')
        .ok_or_else(|| "reviewer JSON incomplete".to_string())?;
    if end < start {
        return Err("reviewer JSON malformed".into());
    }
    Ok(&trimmed[start..=end])
}

fn normalize_severity(v: &str) -> &'static str {
    match v.trim().to_ascii_lowercase().as_str() {
        "blocker" | "critical" | "high" | "error" => "blocker",
        "suggestion" | "info" | "minor" | "low" => "suggestion",
        _ => "warning",
    }
}

fn normalize_status(v: &str) -> &'static str {
    match v.trim().to_ascii_lowercase().as_str() {
        "resolved" => "resolved",
        "waived" => "waived",
        _ => "open",
    }
}

pub fn parse_review_input(text: &str, gate_name: &str) -> Result<ReviewInput, String> {
    let value: Value =
        serde_json::from_str(json_object_slice(text)?).map_err(|e| format!("review JSON invalid: {e}"))?;
    let req: Vec<String> = required_checks(gate_name).into_iter().map(str::to_string).collect();
    let checks_completed: Vec<String> = value
        .get("checksCompleted")
        .or_else(|| value.get("checks_completed"))
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .filter(|s| !s.trim().is_empty())
                .collect::<Vec<_>>()
        })
        .filter(|v| !v.is_empty())
        .unwrap_or(req);

    let mut findings = Vec::new();
    if let Some(arr) = value.get("findings").and_then(Value::as_array) {
        for f in arr {
            let msg = f
                .get("message")
                .or_else(|| f.get("text"))
                .or_else(|| f.get("title"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if msg.is_empty() {
                continue;
            }
            let severity = normalize_severity(f.get("severity").and_then(Value::as_str).unwrap_or("warning"));
            let status = normalize_status(f.get("status").and_then(Value::as_str).unwrap_or("open"));
            findings.push(ReviewFinding {
                severity: severity.to_string(),
                status: status.to_string(),
                message: msg,
            });
        }
    }

    if value.get("ok").and_then(Value::as_bool) == Some(false)
        && !findings.iter().any(|f| f.severity == "blocker" && f.status == "open")
    {
        let mut blockers: Vec<String> = value
            .get("issues")
            .or_else(|| value.get("blockers"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .filter(|s| !s.trim().is_empty())
                    .collect()
            })
            .unwrap_or_default();
        if blockers.is_empty() {
            if let Some(r) = value
                .get("reason")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
            {
                blockers.push(r.to_string());
            } else {
                blockers.push("model rejected review (ok=false)".into());
            }
        }
        for msg in blockers {
            findings.push(ReviewFinding {
                severity: "blocker".to_string(),
                status: "open".to_string(),
                message: msg,
            });
        }
    }

    let mut escalations = Vec::new();
    if let Some(arr) = value.get("escalations").and_then(Value::as_array) {
        for e in arr {
            let msg = e
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("needs human review")
                .to_string();
            let blocking = e.get("blocking").and_then(Value::as_bool).unwrap_or(true);
            escalations.push(ReviewEscalation { blocking, message: msg });
        }
    }

    Ok(ReviewInput {
        checks_completed,
        findings,
        escalations,
    })
}

fn normalize_outcome(v: &str) -> String {
    match v.trim().to_ascii_lowercase().as_str() {
        "held" | "pass" | "passed" | "safe" | "ok" => "held".into(),
        "breached" | "fail" | "failed" | "vulnerable" => "breached".into(),
        "uncertain" | "unknown" | "maybe" => "uncertain".into(),
        other => other.to_string(),
    }
}

pub fn parse_redteam_report(text: &str) -> Result<RedteamReport, String> {
    let trimmed = text.trim();
    let first_brace = trimmed.find('{');
    let first_bracket = trimmed.find('[');
    let value: Value = if matches!((first_bracket, first_brace), (Some(b), f) if f.map(|fpos| b < fpos).unwrap_or(true))
    {
        let end = trimmed.rfind(']').ok_or("attacks array incomplete")?;
        serde_json::from_str(&trimmed[first_bracket.unwrap()..=end])
            .map_err(|e| format!("attacks JSON invalid: {e}"))?
    } else {
        serde_json::from_str(json_object_slice(trimmed)?)
            .map_err(|e| format!("report JSON invalid: {e}"))?
    };
    let arr = value
        .get("attacks")
        .and_then(Value::as_array)
        .or_else(|| value.as_array())
        .ok_or("redteam JSON missing attacks array")?;
    let mut attacks = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let kind = item
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        let outcome = normalize_outcome(item.get("outcome").and_then(Value::as_str).unwrap_or(""));
        let target_ac = item
            .get("targetAc")
            .or_else(|| item.get("target_ac"))
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_string);
        attacks.push(AttackReport {
            id: item
                .get("id")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("A{}", idx + 1)),
            kind,
            target_ac,
            outcome,
            message: item.get("message").and_then(Value::as_str).map(str::to_string),
            repro: item.get("repro").and_then(Value::as_str).map(str::to_string),
        });
    }
    let report = RedteamReport { attacks };
    redteam::validate_report(&report)
        .map_err(|e| format!("redteam report rejected by validator: {e}"))?;
    Ok(report)
}

pub fn review_pause_reason(gate_name: &str, err: &str) -> String {
    let label = match gate_name {
        "redteam" => "红队评审",
        "architect_review" => "计划架构评审",
        other => other,
    };
    let short: String = err.chars().take(240).collect();
    format!("{label}执行失败（{short}），未自动放行。请点击「继续」重试评审，或调整计划/模型后继续")
}

#[allow(clippy::too_many_arguments)]
async fn run_readonly_session_text(
    forge: &Arc<Forge>,
    svc: &MissionService,
    hooks: &Arc<dyn RunnerHooks>,
    mission_id: &str,
    session_id: &str,
    workspace: &Path,
    mut spec: SessionSpec,
    user_prompt: &str,
    timeout: Duration,
    trace_label: &str,
    sandbox_tier: SandboxTier,
) -> Result<String, String> {
    let state = svc.state(mission_id)?;
    let project = forge.projects.project_for_workspace(&state.project_id).map_err(|e| e.to_string())?;
    if workspace != Path::new(&project.root) {
        return Err("review workspace changed".into());
    }
    let graph = forge.workspace_graph(&project).map_err(|e| e.to_string())?;
    let changed: Vec<_> = state.attempts.iter().filter(|a| a.status == "accepted")
        .flat_map(|a| a.changed_files.iter().cloned()).collect();
    let mut files = crate::context::task_context_items(workspace, &changed, &[], graph.as_ref());
    files.extend(crate::context::review_impacts(workspace, &changed, graph.as_ref()));
    let context = crate::context::mission_context(forge, &state.project_id, session_id, &state.objective,
        hooks.workspace_context(workspace, &state), files, workspace, graph.as_ref());
    spec.system_prompt.push_str(&context);
    let gateway = Arc::new(
        ToolGateway::new(workspace, WritePolicy::Deny)
            .map_err(|e| e.to_string())?
            .with_codegraph(graph)
            .with_sandbox_tier(sandbox_tier)
            .with_mcp_dir(forge.data_dir.clone())
            .with_storage(forge.storage.clone(), None),
    );
    let router = hooks.tool_router();
    router
        .register(session_id, gateway.clone())
        .map_err(|e| e.to_string())?;
    let _lease = GatewayLease {
        router,
        session_id: session_id.to_string(),
        gateway,
    };

    let runtime = hooks.runtime(&forge.data_dir).await?;
    svc.check_execution(mission_id)?;
    let mut buf = String::new();
    let mut last_flush = Instant::now();
    let run = run_prompt_turn(
        runtime,
        session_id,
        Some(spec),
        &format!("inv-{session_id}"),
        user_prompt,
        Vec::new(),
        timeout,
        false,
        |method, params, _state| {
            match method {
                "agent.textDelta" => {
                    buf.push_str(event_field(params, "text"));
                    if last_flush.elapsed() >= Duration::from_millis(700)
                        || buf.chars().count() > 320
                    {
                        hooks.on_trace(forge, mission_id, trace_label, "text", None, buf.trim());
                        buf.clear();
                        last_flush = Instant::now();
                    }
                }
                "agent.toolStarted" => {
                    let name = event_field(params, "name");
                    hooks.on_trace(
                        forge,
                        mission_id,
                        trace_label,
                        "tool",
                        Some(name),
                        &summarize_tool_detail(params),
                    );
                }
                "agent.usage" => {
                    record_usage_span(&forge.storage, mission_id, Some(trace_label), params);
                }
                _ => {}
            }
            LoopControl::Continue
        },
        |_| match svc.state(mission_id) {
            Ok(st) if st.status == STATUS_RUNNING => None,
            Ok(st) => Some(LoopControl::Fail(format!("mission {}", st.status))),
            Err(_) => Some(LoopControl::Fail("mission deleted".into())),
        },
        |_| Vec::new(),
    )
    .await?;
    if !buf.trim().is_empty() {
        hooks.on_trace(forge, mission_id, trace_label, "text", None, buf.trim());
    }
    if run.text.trim().is_empty() {
        return Err("model returned empty reply".into());
    }
    Ok(run.text)
}

pub(crate) async fn run_review_gate(
    forge: &Arc<Forge>,
    svc: &MissionService,
    hooks: &Arc<dyn RunnerHooks>,
    mission_id: &str,
    gate_id: &str,
    gate_name: &str,
) -> Result<(), String> {
    let state = svc.state(mission_id)?;
    if state.status != STATUS_RUNNING
        || !state
            .gates
            .iter()
            .any(|g| g.id == gate_id && g.status == "waiting_review")
    {
        return Ok(());
    }
    let project = forge.projects.project_for_workspace(&state.project_id).map_err(|e| e.to_string())?;
    let workspace = PathBuf::from(&project.root);
    let profile = hooks.resolve_execution(forge, &state, None);

    if gate_name == "redteam" {
        let tasks_desc: Vec<String> = state
            .tasks
            .iter()
            .filter(|t| t.status == "merged")
            .map(|t| {
                let changed: Vec<String> = state
                    .attempts
                    .iter()
                    .rev()
                    .find(|a| a.task_id.as_deref() == Some(t.id.as_str()) && a.status == "accepted")
                    .map(|a| a.changed_files.clone())
                    .unwrap_or_default();
                format!(
                    "- {} [risk={}]: {} (changed: {})",
                    t.id,
                    t.risk,
                    t.card.objective,
                    if changed.is_empty() {
                        t.card.write_scope.join(", ")
                    } else {
                        changed.join(", ")
                    }
                )
            })
            .collect();
        let system_prompt = "\
You are Forge's adversarial red-team reviewer inspecting implemented mission work.\n\
Use read-only tools to inspect the changed files and verify concrete behavior.\n\
Reply with ONLY a JSON object (no markdown, no prose):\n\
{\"attacks\":[{\"id\":\"A1\",\"kind\":\"boundary\",\"targetAc\":null,\"outcome\":\"held\",\"message\":\"what you checked\",\"repro\":\"optional repro\"}]}\n\
Rules:\n\
- Provide 2 to 10 concrete attack checks across kinds: property, boundary, fuzz, fake_impl, contract, concurrency, security, incident.\n\
- kind MUST be one of those 8 values. outcome MUST be one of held, breached, uncertain.\n\
- Use \"breached\" ONLY when you found a real, concrete bug in the code and explain it in message with evidence. Do not invent breaches.\n\
- Use \"uncertain\" only when a critical check cannot be verified from code alone. Use \"held\" for checks that held."
            .to_string();
        let user_prompt = format!(
            "Goal: {}\nProject root: {}\nTasks:\n{}\n\nRun red-team checks now for the implemented changes.",
            state.objective,
            workspace.display(),
            tasks_desc.join("\n")
        );
        let mut last_err = String::new();
        for attempt_no in 1..=2 {
            let session_id = format!(
                "mission-rt-{}-{}-{}",
                mission_id,
                &gate_id[gate_id.len().saturating_sub(24)..],
                attempt_no
            );
            hooks.on_trace(
                forge,
                mission_id,
                gate_id,
                "status",
                None,
                &format!("正在进行红队安全评审（第 {attempt_no} 次）…"),
            );
            let spec = SessionSpec {
                session_id: session_id.clone(),
                workspace_id: state.project_id.clone(),
                cwd: workspace.to_string_lossy().into_owned(),
                system_prompt: system_prompt.clone(),
                model: profile.model.clone(),
                thinking_level: Some("medium".into()),
                skills: vec![],
                tools: forge_tools::readonly_mission_tool_names_with_plugins(&profile.plugins),
                custom_tools: profile.plugins.custom_tool_schemas(),
                persistence: None,
            };
            match run_readonly_session_text(
                forge,
                svc,
                hooks,
                mission_id,
                &session_id,
                &workspace,
                spec,
                &user_prompt,
                Duration::from_secs(180),
                gate_id,
                profile.sandbox_tier,
            )
            .await
            {
                Ok(text) => match parse_redteam_report(&text) {
                    Ok(report) => {
                        let cur = svc.state(mission_id)?;
                        if cur.status != STATUS_RUNNING
                            || !cur
                                .gates
                                .iter()
                                .any(|g| g.id == gate_id && g.status == "waiting_review")
                        {
                            return Ok(());
                        }
                        let total = report.attacks.len();
                        match svc.execute(
                            mission_id,
                            Command::SubmitRedteamReport {
                                gate_id: gate_id.to_string(),
                                report,
                            },
                            "redteam",
                            None,
                        ) {
                            Ok(st) => {
                                let gstatus = st
                                    .gates
                                    .iter()
                                    .find(|g| g.id == gate_id)
                                    .map(|g| g.status.as_str())
                                    .unwrap_or("");
                                if gstatus == "failed" {
                                    hooks.on_trace(
                                        forge,
                                        mission_id,
                                        gate_id,
                                        "status",
                                        None,
                                        &format!("红队发现 {total} 项检查中的突破项，已记录 Finding 并暂停任务等待人工处理"),
                                    );
                                    if st.status == STATUS_RUNNING {
                                        let _ = svc.execute(
                                            mission_id,
                                            Command::Pause {
                                                reason: Some(format!(
                                                    "红队评审发现风险突破（共 {} 条检查，发现项已记录）。已暂停：在下方输入修复要求发送即可自动安排修复并重跑验证/红队，或点「继续」按发现项安排修复，也可回滚到计划阶段重规划",
                                                    total
                                                )),
                                            },
                                            "redteam",
                                            None,
                                        );
                                    }
                                } else if gstatus == "waiting_human" {
                                    hooks.on_trace(
                                        forge,
                                        mission_id,
                                        gate_id,
                                        "status",
                                        None,
                                        "红队存在不确定攻击面，已转为人工确认（见下方卡片）",
                                    );
                                } else {
                                    hooks.on_trace(
                                        forge,
                                        mission_id,
                                        gate_id,
                                        "status",
                                        None,
                                        &format!("红队评审通过（{total} 项攻击检查全部 held）"),
                                    );
                                }
                                return Ok(());
                            }
                            Err(e) => last_err = format!("submit redteam report failed: {e}"),
                        }
                    }
                    Err(pe) => last_err = pe,
                },
                Err(se) => last_err = se,
            }
            hooks.on_trace(
                forge,
                mission_id,
                gate_id,
                "status",
                None,
                &format!(
                    "第 {attempt_no} 次红队评审未完成：{}，准备重试",
                    last_err.chars().take(160).collect::<String>()
                ),
            );
        }
        return Err(format!("redteam review failed after 2 attempts: {last_err}"));
    }

    // Default: architect_review
    let cards: Vec<String> = state
        .tasks
        .iter()
        .filter(|t| !matches!(t.status.as_str(), "stale" | "superseded" | "merged"))
        .map(|t| {
            format!(
                "- {} [risk={}]: {} (scope: {}, deps: {:?})",
                t.id,
                t.risk,
                t.card.objective,
                t.card.write_scope.join(","),
                t.card.depends_on
            )
        })
        .collect();
    let system_prompt = "\
You are a pragmatic software architect reviewing a Mission task DAG before implementation.\n\
Check contract consistency (cards), file writeScope overlaps (scope), and missing dependency blockers (scope). \
Use read-only tools if you need to check existing files. Approve reasonable plans.\n\
Reply ONLY with compact JSON (no markdown): either {\"ok\":true} or {\"ok\":false,\"issues\":[\"concrete blocker 1\"]}."
        .to_string();
    let user_prompt = format!(
        "Goal: {}\nTasks:\n{}\n\nReview this task plan now and reply with the JSON verdict.",
        state.objective,
        cards.join("\n")
    );
    let mut last_err = String::new();
    for attempt_no in 1..=2 {
        let session_id = format!("mission-arch-{}-{}", mission_id, forge_domain::now_millis());
        hooks.on_trace(
            forge,
            mission_id,
            gate_id,
            "status",
            None,
            &format!("正在进行计划架构评审（第 {attempt_no} 次）…"),
        );
        let spec = SessionSpec {
            session_id: session_id.clone(),
            workspace_id: state.project_id.clone(),
            cwd: workspace.to_string_lossy().into_owned(),
            system_prompt: system_prompt.clone(),
            model: profile.model.clone(),
            thinking_level: Some("low".into()),
            skills: vec![],
            tools: forge_tools::readonly_mission_tool_names_with_plugins(&profile.plugins),
            custom_tools: profile.plugins.custom_tool_schemas(),
            persistence: None,
        };
        match run_readonly_session_text(
            forge,
            svc,
            hooks,
            mission_id,
            &session_id,
            &workspace,
            spec,
            &user_prompt,
            Duration::from_secs(120),
            gate_id,
            profile.sandbox_tier,
        )
        .await
        {
            Ok(text) => match parse_review_input(&text, gate_name) {
                Ok(input) => {
                    let cur = svc.state(mission_id)?;
                    if cur.status != STATUS_RUNNING
                        || !cur
                            .gates
                            .iter()
                            .any(|g| g.id == gate_id && g.status == "waiting_review")
                    {
                        return Ok(());
                    }
                    match svc.execute(
                        mission_id,
                        Command::SubmitReview {
                            gate_id: gate_id.to_string(),
                            review: input,
                            decided_by: "architect".into(),
                        },
                        "architect",
                        None,
                    ) {
                        Ok(st) => {
                            let gstatus = st
                                .gates
                                .iter()
                                .find(|g| g.id == gate_id)
                                .map(|g| g.status.as_str())
                                .unwrap_or("");
                            let msg = match gstatus {
                                "passed" => "计划架构评审通过",
                                "waiting_human" => "架构评审存在需人工裁决项，已转为人工确认",
                                "failed" => "计划架构评审发现阻塞问题，任务已终止",
                                _ => "计划架构评审已提交",
                            };
                            hooks.on_trace(forge, mission_id, gate_id, "status", None, msg);
                            return Ok(());
                        }
                        Err(e) => last_err = format!("submit architect review failed: {e}"),
                    }
                }
                Err(pe) => last_err = pe,
            },
            Err(se) => last_err = se,
        }
        hooks.on_trace(
            forge,
            mission_id,
            gate_id,
            "status",
            None,
            &format!(
                "第 {attempt_no} 次架构评审未完成：{}，准备重试",
                last_err.chars().take(160).collect::<String>()
            ),
        );
    }
    Err(format!("architect review failed after 2 attempts: {last_err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_parser_handles_ok_blockers_escalations_and_markdown() {
        let ok = parse_review_input("{\"ok\": true}", "architect_review").unwrap();
        assert_eq!(ok.checks_completed, vec!["cards", "contracts", "scope"]);
        assert!(ok.findings.is_empty());
        assert_eq!(
            forge_mission::judge::judge_review(&ok, &required_checks("architect_review")),
            forge_mission::judge::Verdict::Approve
        );

        let rejected = parse_review_input(
            "```json\n{\"ok\": false, \"issues\": [\"writeScope overlaps on src/a.ts\"]}\n```",
            "architect_review",
        )
        .unwrap();
        assert_eq!(rejected.findings.len(), 1);
        assert_eq!(rejected.findings[0].severity, "blocker");
        assert_eq!(
            forge_mission::judge::judge_review(&rejected, &required_checks("architect_review")),
            forge_mission::judge::Verdict::Revise(vec!["writeScope overlaps on src/a.ts".into()])
        );

        let esc = parse_review_input(
            "{\"escalations\":[{\"message\":\"ambiguous API contract\"}]}",
            "architect_review",
        )
        .unwrap();
        assert_eq!(esc.escalations.len(), 1);
        assert_eq!(
            forge_mission::judge::judge_review(&esc, &required_checks("architect_review")),
            forge_mission::judge::Verdict::WaitingHuman
        );

        assert!(parse_review_input("no json at all", "architect_review").is_err());
    }

    #[test]
    fn redteam_parser_validates_and_normalizes() {
        let pass = parse_redteam_report(
            "{\"attacks\":[{\"kind\":\"security\",\"outcome\":\"pass\",\"message\":\"checked input\"}]}",
        )
        .unwrap();
        assert_eq!(pass.attacks[0].outcome, "held");
        assert!(matches!(
            redteam::validate_report(&pass),
            Ok(redteam::RedteamVerdict::Pass { .. })
        ));

        let breach = parse_redteam_report(
            "{\"attacks\":[{\"id\":\"x\",\"kind\":\"property\",\"outcome\":\"failed\",\"message\":\"overflow\"}]}",
        )
        .unwrap();
        assert_eq!(breach.attacks[0].outcome, "breached");
        assert!(matches!(
            redteam::validate_report(&breach),
            Ok(redteam::RedteamVerdict::Breaches(_))
        ));

        let arr = parse_redteam_report("[{\"kind\":\"contract\",\"outcome\":\"uncertain\"}]").unwrap();
        assert_eq!(arr.attacks.len(), 1);

        assert!(parse_redteam_report("{\"attacks\":[]}").is_err());
        assert!(
            parse_redteam_report("{\"attacks\":[{\"kind\":\"magic\",\"outcome\":\"held\"}]}").is_err()
        );
        assert!(parse_redteam_report("not json").is_err());
    }

    #[test]
    fn readonly_tools_exclude_writes_and_shell() {
        let tools = readonly_tools();
        assert!(tools.contains(&"read_file".to_string()));
        for bad in ["write_file", "edit_file", "run_command"] {
            assert!(!tools.contains(&bad.to_string()));
        }
        assert!(review_pause_reason("redteam", "bad json").contains("红队评审"));
        assert!(review_pause_reason("architect_review", "timeout").contains("架构评审"));
    }
}
