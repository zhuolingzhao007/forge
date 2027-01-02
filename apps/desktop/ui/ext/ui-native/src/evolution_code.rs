//! Desktop routes and background job orchestration for L5 self-bootstrap
//! ("Forge updates Forge"). All long steps run inside `evolution_eval::start_job`
//! and are polled via `/evolution/job/status` so ForgeApi route threads never block.

use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use forge_application::evolution::{CodePatchFile, CodePatchSpec, find_forge_repo_root};
use forge_application::{EvolutionService, Forge, LabService};
use forge_domain::evolution::EvolutionProposal;
use serde_json::{Value, json};

mod draft;
mod evaluation;
mod replay;
pub(crate) use draft::start_draft_job;
pub(crate) use evaluation::start_build_eval_job;
pub(crate) use replay::start_code_agent_replay_job;

pub(crate) fn code_build_lock() -> &'static tokio::sync::Mutex<()> {
    static LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| tokio::sync::Mutex::new(()))
}

fn str_param<'a>(params: &'a Value, key: &str) -> Option<&'a str> {
    params
        .get(key)
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn model_tuple(params: &Value) -> Option<(String, String)> {
    str_param(params, "modelRef")
        .or_else(|| str_param(params, "model"))
        .and_then(|s| s.split_once("::"))
        .map(|(p, m)| (p.to_string(), m.to_string()))
}

fn default_model_tuple(data_dir: &Path) -> Option<(String, String)> {
    let (models, _) = crate::ui_settings::load_models(data_dir);
    models.first().map(|m| (m.provider.clone(), m.id.clone()))
}

fn parse_model_json_object(text: &str) -> Result<Value, String> {
    let mut t = text.trim();
    if let Some(rest) = t.strip_prefix("```json") {
        t = rest;
    } else if let Some(rest) = t.strip_prefix("```") {
        t = rest;
    }
    let t = t.trim_end_matches("```").trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Ok(v);
    }
    let start = t
        .find('{')
        .ok_or_else(|| format!("模型回复不是 JSON 对象：{}", tail(t, 400)))?;
    let end = t
        .rfind('}')
        .ok_or_else(|| format!("模型回复 JSON 未闭合：{}", tail(t, 400)))?;
    if end <= start {
        return Err(format!("模型回复 JSON 为空：{}", tail(t, 400)));
    }
    serde_json::from_str(&t[start..=end]).map_err(|e| {
        format!(
            "解析模型 JSON 失败: {e}；片段：{}",
            tail(&t[start..=end], 500)
        )
    })
}

fn tail(s: &str, max: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    let start = chars.len().saturating_sub(max);
    chars[start..].iter().collect()
}

fn list_source_files(repo_root: &Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["ls-files", "--", "*.rs", "*.ts", "*.tsx"])
        .output();
    let mut files: Vec<String> = match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        _ => Vec::new(),
    };
    if files.is_empty() {
        for sub in [
            "crates",
            "runtime/pi/src",
            "apps/desktop/ui/src",
            "apps/desktop/ui/ext/ui-native/src",
        ] {
            walk_source_files(&repo_root.join(sub), repo_root, &mut files, 0);
        }
    }
    files.retain(|f| forge_application::evolution::validate_patch_path(f).is_ok());
    files.sort();
    files.dedup();
    files
}

fn walk_source_files(dir: &Path, root: &Path, out: &mut Vec<String>, depth: usize) {
    if depth > 8 || out.len() > 2000 {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk_source_files(&p, root, out, depth + 1);
        } else if let Ok(rel) = p.strip_prefix(root) {
            let s = rel.to_string_lossy().replace('\\', "/");
            if forge_application::evolution::validate_patch_path(&s).is_ok() {
                out.push(s);
            }
        }
    }
}

/// Generate a real Forge source patch with the LLM from real file contents, preview diffs,
/// and persist into a new or existing proposal.
fn proposal_json_with_diffs(_evo: &EvolutionService, proposal: &EvolutionProposal) -> Value {
    let mut v = serde_json::to_value(proposal).unwrap_or_else(|_| json!({}));
    v["isCodePatch"] = json!(proposal.proposed_change.get("code_patch").is_some());
    v
}

pub(crate) fn dispatch_code_route(
    forge: &Forge,
    route: &str,
    params: &Value,
) -> Result<Value, String> {
    let data_dir = forge.data_dir.clone();
    let evo = forge.evolution();
    match route {
        "/evolution/code/propose" => {
            let spec: CodePatchSpec =
                if let Some(files) = params.get("files").and_then(|v| v.as_array()) {
                    let mut list = Vec::new();
                    for f in files {
                        list.push(CodePatchFile {
                            path: str_param(f, "path").unwrap_or("").to_string(),
                            content: f
                                .get("content")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string(),
                            expected_blake3: str_param(f, "expected_blake3").map(str::to_string),
                        });
                    }
                    CodePatchSpec {
                        summary: str_param(params, "summary").unwrap_or("").to_string(),
                        forge_repo: str_param(params, "forgeRepo").map(str::to_string),
                        files: list,
                    }
                } else if let Some(raw) = params.get("codePatch") {
                    serde_json::from_value(raw.clone())
                        .map_err(|e| format!("codePatch 解析失败: {e}"))?
                } else {
                    return Err("缺少 files 或 codePatch".into());
                };
            let repo_root = find_forge_repo_root(
                &data_dir,
                str_param(params, "forgeRepo").or(spec.forge_repo.as_deref()),
            )?;
            let p = evo
                .create_code_patch_proposal(
                    str_param(params, "opportunityId"),
                    str_param(params, "title"),
                    str_param(params, "hypothesis").unwrap_or(""),
                    &spec,
                    &repo_root,
                )
                .map_err(|e| e.to_string())?;
            Ok(
                json!({ "proposal": proposal_json_with_diffs(&evo, &p), "proposalId": p.id.as_str() }),
            )
        }
        "/evolution/code/draft" => {
            let instruction = str_param(params, "instruction").unwrap_or("").to_string();
            let proposal_id = str_param(params, "proposalId").map(str::to_string);
            let target_paths = params
                .get("targetPaths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim).map(str::to_string))
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_default();
            let forge_repo = str_param(params, "forgeRepo").map(str::to_string);
            let res = start_draft_job(
                data_dir,
                instruction,
                proposal_id,
                target_paths,
                forge_repo,
                model_tuple(params),
            )?;
            Ok(res)
        }
        "/evolution/code/build-eval" => {
            let proposal_id = str_param(params, "proposalId")
                .ok_or("missing proposalId")?
                .to_string();
            let reps = params
                .get("repetitions")
                .and_then(|v| v.as_u64())
                .map(|n| n as usize);
            let res = start_build_eval_job(
                data_dir,
                proposal_id,
                str_param(params, "forgeRepo").map(str::to_string),
                reps,
                true,
            )?;
            Ok(res)
        }
        "/evolution/code/agent-replay" => {
            let proposal_id = str_param(params, "proposalId")
                .ok_or("missing proposalId")?
                .to_string();
            let res = start_code_agent_replay_job(
                data_dir,
                proposal_id,
                str_param(params, "fixtureDir").map(str::to_string),
                str_param(params, "modelRef").map(str::to_string),
            )?;
            Ok(res)
        }
        "/evolution/code/package" => {
            let proposal_id = str_param(params, "proposalId").ok_or("missing proposalId")?;
            let bundle = evo
                .package_code_bundle(proposal_id, str_param(params, "label"))
                .map_err(|e| e.to_string())?;
            Ok(json!({ "bundle": bundle }))
        }
        "/evolution/code/promote" => {
            let proposal_id = str_param(params, "proposalId").ok_or("missing proposalId")?;
            let approved_by = str_param(params, "approvedBy")
                .or_else(|| str_param(params, "approved_by"))
                .unwrap_or("desktop-user");
            let override_reason = str_param(params, "overrideReason")
                .or_else(|| str_param(params, "override_reason"));
            let (promotion, pointer, bundle) = evo
                .promote_code_bundle(proposal_id, approved_by, override_reason)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "promotion": promotion,
                "pointer": pointer,
                "bundle": bundle,
                "activationNotice": activation_notice(&bundle),
            }))
        }
        "/evolution/code/rollback" => {
            let proposal_id = str_param(params, "proposalId").ok_or("missing proposalId")?;
            let approved_by = str_param(params, "approvedBy").unwrap_or("desktop-user");
            let (rec, pointer) = evo
                .rollback_code_bundle(proposal_id, approved_by)
                .map_err(|e| e.to_string())?;
            let active = evo.active_forge_bundle().ok().flatten();
            Ok(json!({
                "promotion": rec,
                "pointer": pointer,
                "activeBundle": active,
                "activationNotice": "已切回上一个 Forge 运行时包，桌面开发宿主将重新加载已还原的界面文件。",
            }))
        }
        "/evolution/code/active" => {
            let active = evo.active_forge_bundle().map_err(|e| e.to_string())?;
            let bundles = LabService::new(forge.storage.clone(), &data_dir)
                .list_bundles(Some(forge_application::evolution::CODE_PATCH_TARGET_ID), 20)
                .map_err(|e| e.to_string())?;
            Ok(json!({
                "activeBundle": active,
                "bundles": bundles,
                "desktopUiActive": forge_application::desktop_ui_active_marker(&data_dir),
                "defaultRepo": find_forge_repo_root(&data_dir, None).ok().map(|p| p.to_string_lossy().into_owned()),
                "defaultFixtureDir": crate::evolution_eval::default_fixture_display_dir(&data_dir),
            }))
        }
        "/evolution/code/context" => {
            let paths: Vec<String> = params
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let files = evo
                .read_source_context(str_param(params, "forgeRepo"), &paths)
                .map_err(|e| e.to_string())?;
            Ok(json!({ "files": files }))
        }
        "/evolution/code/bundle/rollback" => {
            // Roll back bundle even from a non-proposal context (e.g. Lab page rollback button).
            let approved_by = str_param(params, "approvedBy").unwrap_or("desktop-user");
            let lab = LabService::new(forge.storage.clone(), &data_dir);
            let (rec, pointer) = lab
                .rollback_bundle(
                    forge_application::evolution::CODE_PATCH_TARGET_ID,
                    forge_domain::GLOBAL_SCOPE_KIND,
                    forge_domain::GLOBAL_SCOPE_ID,
                    Some(approved_by),
                )
                .map_err(|e| e.to_string())?;
            let active = lab
                .active_bundle(
                    forge_application::evolution::CODE_PATCH_TARGET_ID,
                    forge_domain::GLOBAL_SCOPE_KIND,
                    forge_domain::GLOBAL_SCOPE_ID,
                )
                .ok()
                .flatten();
            Ok(json!({ "promotion": rec, "pointer": pointer, "activeBundle": active }))
        }
        _ => Err(format!("unknown code evolution route: {route}")),
    }
}

fn activation_notice(bundle: &forge_domain::RuntimeBundle) -> String {
    let ui = bundle
        .manifest
        .get("desktop_ui")
        .and_then(|v| v.get("files"))
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let mut notice = format!(
        "已激活 Forge 运行时包 rev {}（{}）。",
        bundle.revision, bundle.label
    );
    if ui > 0 {
        notice.push_str(&format!(
            "已备份并更新 {ui} 个桌面源文件，开发宿主将重新加载。"
        ));
    }
    if forge_application::bundle_pi_runtime_dir(&bundle.manifest).is_some() {
        notice.push_str("新的模型会话将使用包内 Pi 运行时。");
    }
    notice
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[tokio::test]
    #[ignore = "executed by LabHarness in a disposable fixture workspace"]
    async fn desktop_bootstrap_contract() {
        let workspace = std::env::current_dir().unwrap();
        let data_dir = forge_application::default_data_dir();
        let hash = std::env::var("FORGE_SELFTEST_BLAKE3").unwrap();
        assert_eq!(data_dir, workspace.join(".forge-selftest-data"));
        let forge = crate::forge_for(&data_dir).unwrap();
        forge.projects.open_project(&workspace).unwrap();
        let response = crate::handle("/bootstrap", "{}").unwrap();
        let bootstrap: Value = serde_json::from_str(&response).unwrap();
        let report = json!({
            "appVersion": bootstrap["appVersion"],
            "projects": bootstrap["projects"],
            "runs": bootstrap["runs"],
            "sequence": forge.storage.latest_event_seq().unwrap(),
            "binary_blake3": hash,
        });
        fs::write("selftest-result.json", report.to_string()).unwrap();
    }

    #[tokio::test]
    #[ignore = "executed by LabHarness for an explicit model replay"]
    async fn desktop_agent_replay() {
        use forge_application::{SubjectKind, SubjectRuntime};
        let data_dir = PathBuf::from(std::env::var_os("FORGE_DATA_DIR").unwrap());
        let prompt = std::env::var("FORGE_REPLAY_PROMPT").unwrap();
        let model = std::env::var("FORGE_REPLAY_MODEL").unwrap();
        let model = model
            .split_once("::")
            .map(|(provider, id)| forge_protocol::runtime::ModelRef {
                provider: provider.into(),
                id: id.into(),
            })
            .or_else(|| crate::evolution_eval::model_ref_for_replay(&data_dir));
        let subject = crate::evolution_eval::PiReplaySubject {
            data_dir,
            subject_id: "desktop-replay".into(),
            kind: SubjectKind::Replay,
            system_extra: String::new(),
            extra_skills: Vec::new(),
            model,
            timeout: std::time::Duration::from_secs(420),
        };
        let outcome = subject
            .run_in_workspace(&std::env::current_dir().unwrap(), &prompt)
            .await
            .unwrap();
        assert!(outcome.success, "{}: {}", subject.id(), outcome.stderr_tail);
        println!("{}", outcome.stdout_tail);
    }

    #[test]
    fn code_routes_validate_paths_create_proposal_and_block_generic_promote() {
        let dir = std::env::temp_dir().join(format!(
            "forge-code-routes-{}",
            crate::evolution_eval::unique_tag()
        ));
        fs::create_dir_all(&dir).unwrap();
        let forge = Forge::open(&dir).unwrap();

        let bad = dispatch_code_route(
            &forge,
            "/evolution/code/propose",
            &json!({
                "summary": "bad",
                "files": [{"path": "migrations/evil.sql", "content": "drop table x;"}]
            }),
        );
        assert!(bad.is_err(), "migration path must be rejected by route");

        let ok = dispatch_code_route(
            &forge,
            "/evolution/code/propose",
            &json!({
                "summary": "改进项目列表",
                "hypothesis": "验证路由闭环",
                "files": [{"path": "apps/desktop/ui/ext/ui-native/src/history.rs", "content": "// test code patch body\n"}]
            }),
        )
        .unwrap();
        let pid = ok["proposalId"].as_str().unwrap().to_string();
        assert!(!pid.is_empty());
        assert_eq!(ok["proposal"]["target_kind"], "runtime_component");

        assert!(
            forge
                .evolution()
                .promote(&pid, Some("tester"), "global", "*")
                .is_err()
        );

        let active = dispatch_code_route(&forge, "/evolution/code/active", &json!({})).unwrap();
        assert!(active["activeBundle"].is_null());
        let default_repo = active["defaultRepo"].as_str().unwrap_or("");
        assert!(
            !default_repo.is_empty() && std::path::Path::new(default_repo).is_dir(),
            "defaultRepo must point at an existing repo root: {default_repo}"
        );

        // Also verify propose_config creates a tool candidate inside this isolated forge.
        let prop = forge
            .evolution()
            .create_config_candidate(
                None,
                "tool",
                "global",
                json!({"max_read_chars": 9000}),
                "t",
                None,
            )
            .unwrap();
        assert_eq!(prop.target_kind.as_str(), "tool");
        drop(prop);
        drop(forge);
        let _ = fs::remove_dir_all(dir);
    }
}
