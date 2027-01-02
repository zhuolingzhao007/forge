//! Background draft orchestration for Forge code proposals.
use super::{default_model_tuple, list_source_files, parse_model_json_object};
use crate::evolution_eval::start_job;
use forge_application::Forge;
use forge_application::evolution::{CodePatchFile, CodePatchSpec, find_forge_repo_root};
use forge_domain::evolution::EvolutionProposal;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

pub(crate) fn start_draft_job(
    data_dir: PathBuf,
    instruction: String,
    proposal_id: Option<String>,
    target_paths: Vec<String>,
    forge_repo: Option<String>,
    model: Option<(String, String)>,
) -> Result<Value, String> {
    if instruction.trim().is_empty() {
        return Err("请填写希望 Forge 自我改进的代码需求（instruction）".into());
    }
    // Preflight repo location synchronously so bad repo path errors immediately.
    let repo_root = find_forge_repo_root(&data_dir, forge_repo.as_deref())?;

    let proposal_label = proposal_id.clone().unwrap_or_default();
    let job_id = start_job("code_draft", &proposal_label, move |log| async move {
        let forge = Forge::open(&data_dir).map_err(|e| format!("打开 Forge 失败: {e}"))?;
        let evo = forge.evolution();
        let model = model.or_else(|| default_model_tuple(&data_dir));
        let thinking = crate::ui_settings::load_ui_settings(&data_dir)
            .thinking_level
            .unwrap_or_else(|| "medium".into());

        let paths_to_read: Vec<String> = if !target_paths.is_empty() {
            for p in &target_paths {
                forge_application::evolution::validate_patch_path(p).map_err(|e| e.to_string())?;
            }
            target_paths.into_iter().take(6).collect()
        } else {
            log("第 1 步：让模型从真实源码文件清单中选择需要阅读的文件…");
            let all_files = list_source_files(&repo_root);
            let listing = all_files
                .iter()
                .take(1200)
                .cloned()
                .collect::<Vec<_>>()
                .join("\n");
            let sys1 = "You are Forge's self-bootstrap planner. Pick the 1-4 real Forge source files (paths from the provided list) that must be read and modified to implement the user's code change request. Return ONLY JSON: {\"paths\": [\"path1\", \"path2\"], \"rationale\": \"...\"}. Prefer existing files over new files; never pick migrations/ or Cargo.toml.";
            let user1 =
                format!("User request:\n{instruction}\n\nCandidate source file paths:\n{listing}");
            let text1 = crate::model_once::prompt_model_once(
                &data_dir,
                sys1,
                &user1,
                model.clone(),
                thinking.clone(),
                120,
            )
            .await?;
            let v1 = parse_model_json_object(&text1)?;
            let raw_paths: Vec<String> = v1
                .get("paths")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(str::trim).map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let mut valid: Vec<String> = Vec::new();
            for p in raw_paths {
                if all_files.contains(&p) && !valid.contains(&p) {
                    valid.push(p);
                }
            }
            if valid.is_empty() {
                return Err("模型没有选出有效的 Forge 源文件路径；请在「指定源码文件」输入框手动填写文件路径（如 crates/forge-xxx/src/lib.rs）后重试".into());
            }
            log(&format!(
                "模型选择阅读 {} 个文件：{}",
                valid.len(),
                valid.join(", ")
            ));
            valid
        };

        log("第 2 步：读取所选文件的真实源码内容与 BLAKE3…");
        let contexts = evo
            .read_source_context(Some(&repo_root.to_string_lossy()), &paths_to_read)
            .map_err(|e| format!("读取源码上下文失败: {e}"))?;
        let mut blake_map = std::collections::HashMap::new();
        let mut context_block = String::new();
        for c in &contexts {
            let path = c
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let exists = c.get("exists").and_then(|v| v.as_bool()).unwrap_or(false);
            let hash = c
                .get("blake3")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            blake_map.insert(path.clone(), (exists, hash.clone()));
            let content = c.get("content").and_then(|v| v.as_str()).unwrap_or("");
            context_block.push_str(&format!(
                "\n\n=== FILE: {path} (exists={exists}, blake3={hash}, truncated={}) ===\n{content}",
                c.get("truncated").and_then(|v| v.as_bool()).unwrap_or(false)
            ));
        }

        log("第 3 步：模型基于真实源码生成完整文件替换补丁…");
        let sys2 = r#"You are Forge's self-modifying software engineer. Produce a minimal, correct source patch for the Forge repository based ONLY on the real file contents provided.
Return ONLY a JSON object (no markdown fences, no prose outside JSON):
{
  "summary": "<concise Chinese summary of the change>",
  "hypothesis": "<why this change achieves the goal and remains compatible>",
  "files": [
    {"path": "<exact relative path>", "content": "<COMPLETE new file content after edit>"}
  ]
}
Hard rules:
- Each `content` must be the ENTIRE file content (not a diff, not an excerpt, no `...` placeholders) so it compiles as-is.
- Preserve existing code structure, imports and tests; never delete or weaken tests to make checks pass.
- Do not modify files outside the provided list unless strictly required and within allowed source directories.
- Never touch migrations/, Cargo.toml, Cargo.lock, .git, credentials, or files with `truncated=true` partially. If a file is truncated, only edit another non-truncated file or return an error in summary.
- Keep the patch small and reviewable."#;
        let user2 = format!(
            "User code-change request:\n{instruction}\n\nReal source files to modify:\n{context_block}"
        );
        let text2 = crate::model_once::prompt_model_once(
            &data_dir,
            sys2,
            &user2,
            model.clone(),
            thinking.clone(),
            240,
        )
        .await?;
        let v2 = parse_model_json_object(&text2)?;
        let raw_files = v2
            .get("files")
            .and_then(|v| v.as_array())
            .ok_or_else(|| "模型返回缺少 files 数组".to_string())?;

        let mut patch_files = Vec::new();
        for rf in raw_files {
            let path = rf
                .get("path")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let content = rf
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let expected = blake_map
                .get(&path)
                .and_then(|(exists, h)| if *exists { Some(h.clone()) } else { None });
            patch_files.push(CodePatchFile {
                path,
                content,
                expected_blake3: expected,
            });
        }
        let spec = CodePatchSpec {
            summary: v2
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or(&instruction)
                .to_string(),
            forge_repo: Some(repo_root.to_string_lossy().into_owned()),
            files: patch_files,
        };
        forge_application::evolution::validate_code_patch_spec(&spec).map_err(|e| e.to_string())?;
        log(&format!(
            "补丁通过路径与格式校验：{} 个文件。计算预览 diff…",
            spec.files.len()
        ));

        // Build diff previews against live repo (read-only).
        let mut previews = Vec::new();
        for f in &spec.files {
            let before = fs::read_to_string(repo_root.join(&f.path)).unwrap_or_default();
            let diff = similar::TextDiff::from_lines(&before, &f.content);
            let mut added = 0usize;
            let mut removed = 0usize;
            for ch in diff.iter_all_changes() {
                match ch.tag() {
                    similar::ChangeTag::Insert => added += 1,
                    similar::ChangeTag::Delete => removed += 1,
                    similar::ChangeTag::Equal => {}
                }
            }
            previews.push(json!({
                "path": f.path,
                "isNew": !repo_root.join(&f.path).exists(),
                "addedLines": added,
                "removedLines": removed,
                "diff": diff.unified_diff().context_radius(3).to_string().chars().take(24_000).collect::<String>(),
            }));
        }

        let hypothesis = v2.get("hypothesis").and_then(|v| v.as_str()).unwrap_or("");
        let proposal: EvolutionProposal = if let Some(pid) = &proposal_id {
            let existing = evo.get_proposal(pid).map_err(|e| e.to_string())?;
            if existing.status == "promoted" || existing.status == "rolled_back" {
                // Create a fresh proposal revision instead of mutating a historical promoted record.
                evo.create_code_patch_proposal(
                    None,
                    Some(&spec.summary),
                    hypothesis,
                    &spec,
                    &repo_root,
                )
                .map_err(|e| e.to_string())?
            } else {
                // Replace code_patch payload on existing non-promoted proposal.
                let mut change = existing.proposed_change.clone();
                change["kind"] = json!("code_patch");
                change["title"] = json!(spec.summary);
                change["code_patch"] = serde_json::to_value(&spec).map_err(|e| e.to_string())?;
                forge
                    .storage
                    .set_evolution_proposal_change(
                        existing.id.as_str(),
                        &change.to_string(),
                        forge_domain::now_millis(),
                    )
                    .map_err(|e| e.to_string())?;
                evo.get_proposal(existing.id.as_str())
                    .map_err(|e| e.to_string())?
            }
        } else {
            evo.create_code_patch_proposal(None, Some(&spec.summary), hypothesis, &spec, &repo_root)
                .map_err(|e| e.to_string())?
        };

        log("代码补丁提案已生成并保存，请审阅 diff 后点击「隔离构建并评测」。");
        Ok(json!({
            "proposalId": proposal.id.as_str(),
            "proposal": proposal,
            "summary": spec.summary,
            "hypothesis": hypothesis,
            "diffs": previews,
        }))
    })?;
    Ok(json!({ "jobId": job_id, "status": "running" }))
}
