use super::{limit_param, str_param};
use crate::host_runtime::forge_for;
use forge_domain::GLOBAL_SCOPE_ID;
use serde_json::{Value, json};
use std::path::Path;

fn scope_params(params: &Value) -> (String, String) {
    (
        str_param(params, "scope_kind")
            .unwrap_or("global")
            .to_string(),
        str_param(params, "scope_id")
            .unwrap_or(GLOBAL_SCOPE_ID)
            .to_string(),
    )
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    match route {
        "/lab/improvements" => {
            let service = forge.evolution();
            let opportunities = service
                .list_opportunities(limit_param(params, 30, 200))
                .map_err(|e| e.to_string())?;
            let proposals = service
                .list_proposals(limit_param(params, 50, 200))
                .map_err(|e| e.to_string())?;
            Ok(json!({"opportunities": opportunities, "proposals": proposals}).to_string())
        }
        "/lab/candidates" => {
            let candidates = forge
                .lab()
                .list_candidates(limit_param(params, 50, 200))
                .map_err(|e| e.to_string())?;
            Ok(json!({"candidates": candidates}).to_string())
        }
        "/lab/candidate/create" => {
            let snapshot = str_param(params, "snapshot_id").ok_or("missing snapshot_id")?;
            let project = str_param(params, "project_id");
            let candidate = forge
                .lab()
                .create_candidate(project.as_deref(), &snapshot, None)
                .map_err(|e| e.to_string())?;
            Ok(json!({"candidate": candidate}).to_string())
        }
        "/lab/candidate/build" => {
            let id = str_param(params, "candidate_id").ok_or("missing candidate_id")?.to_string();
            let lab = forge.lab();
            let job_id = crate::evolution_eval::start_job("lab_build", "", move |log| async move {
                let _guard = crate::evolution_code::code_build_lock().lock().await;
                let candidate = lab.get_candidate(&id).map_err(|e| e.to_string())?;
                if Path::new(&candidate.slot_path) != lab.data_dir().join("lab/slots").join(&id) {
                    return Err("该候选由进化中心管理，请从对应提案构建与评测".into());
                }
                if !matches!(candidate.status.as_str(), "created" | "materialized" | "failed" | "built") {
                    return Err("该候选已结束".into());
                }
                if candidate.status != "built" || candidate.manifest["desktop_ui_build"]["success"] != true {
                    log("正在隔离工作区构建桌面应用…");
                    lab.materialize_candidate(&id).map_err(|e| e.to_string())?;
                    let built = lab.build_candidate_desktop_ui(&id).await.map_err(|e| e.to_string())?;
                    if built.status != "built" {
                        let build = &built.manifest["desktop_ui_build"];
                        return Err(build["error"].as_str().or_else(|| build["stderr_tail"].as_str())
                            .filter(|s| !s.is_empty()).unwrap_or("桌面构建失败").into());
                    }
                }
                log("正在校验并打包桌面产物…");
                let bundle = lab.create_runtime_bundle(
                    &id,
                    forge_application::evolution::CODE_PATCH_TARGET_ID,
                    &format!("桌面候选 {}", id.chars().take(8).collect::<String>()),
                    env!("CARGO_PKG_VERSION"),
                ).map_err(|e| e.to_string())?;
                Ok(json!({"bundleId": bundle.id}))
            })?;
            Ok(json!({"jobId": job_id}).to_string())
        }
        "/lab/releases" => {
            let target = str_param(params, "target");
            let bundles = forge
                .lab()
                .list_bundles(target, limit_param(params, 50, 200))
                .map_err(|e| e.to_string())?;
            let active: Vec<_> = forge
                .evolution()
                .list_active_revisions()
                .map_err(|e| e.to_string())?
                .into_iter()
                .filter(|p| p.target_kind == forge_domain::RUNTIME_BUNDLE_TARGET_KIND)
                .collect();
            Ok(json!({"bundles": bundles, "active": active}).to_string())
        }
        "/lab/active" => {
            let target = str_param(params, "target").ok_or("missing target")?;
            let (scope_kind, scope_id) = scope_params(params);
            let active = forge
                .lab()
                .active_bundle(target, &scope_kind, &scope_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({"active": active}).to_string())
        }
        "/lab/promote" => {
            let bundle_id = str_param(params, "bundle_id").ok_or("missing bundle_id")?;
            let approved_by = str_param(params, "approved_by");
            let (scope_kind, scope_id) = scope_params(params);
            let (promotion, active) = forge
                .lab()
                .promote_bundle(bundle_id, approved_by, &scope_kind, &scope_id)
                .map_err(|e| e.to_string())?;
            Ok(json!({"promotion": promotion, "active": active}).to_string())
        }
        "/lab/rollback" => {
            let target = str_param(params, "target").ok_or("missing target")?;
            let approved_by = str_param(params, "approved_by");
            let (scope_kind, scope_id) = scope_params(params);
            let (promotion, active) = forge
                .lab()
                .rollback_bundle(target, &scope_kind, &scope_id, approved_by)
                .map_err(|e| e.to_string())?;
            Ok(json!({"promotion": promotion, "active": active}).to_string())
        }
        other => Err(format!("unknown engineering route: {other}")),
    }
}
