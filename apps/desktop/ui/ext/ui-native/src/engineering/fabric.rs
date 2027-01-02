use super::{limit_param, resolve_workspace, str_param};
use crate::host_runtime::forge_for;
use forge_artifacts::{CaptureOptions, ObjectStore};
use forge_domain::ProjectId;
use forge_workspace::{Materializer, VirtualWorkspace};
use serde_json::{Value, json};
use std::path::Path;

fn safe_segment(raw: &str) -> Result<&str, String> {
    if raw.is_empty()
        || !raw
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("invalid id for path".into());
    }
    Ok(raw)
}

pub(crate) fn handle(route: &str, params: &Value, data_dir: &Path) -> Result<String, String> {
    let forge = forge_for(data_dir)?;
    match route {
        "/fabric/capture" => {
            let id = str_param(params, "project_id").ok_or("missing project_id")?;
            let root = resolve_workspace(&forge, &json!({"project_id": id}))?;
            let snapshot = ObjectStore::new(data_dir, forge.storage.clone())
                .capture_snapshot(&ProjectId::from(id), root, &CaptureOptions::default())
                .map_err(|e| e.to_string())?;
            Ok(json!({"snapshot": snapshot}).to_string())
        }
        "/fabric/snapshots" => {
            let project_id = str_param(params, "project_id");
            let limit = limit_param(params, 50, 500);
            let snapshots = forge
                .storage
                .list_project_snapshots(project_id, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({"snapshots": snapshots}).to_string())
        }
        "/fabric/layers" => {
            let snapshot = str_param(params, "snapshot_id");
            let limit = limit_param(params, 50, 500);
            let layers = forge
                .storage
                .list_workspace_layers(snapshot, limit)
                .map_err(|e| e.to_string())?;
            Ok(json!({"layers": layers}).to_string())
        }
        "/fabric/layer/fork" => {
            let snapshot_id = str_param(params, "snapshot_id").ok_or("missing snapshot_id")?;
            let owner = str_param(params, "owner").unwrap_or("ui");
            let workspace =
                VirtualWorkspace::fork(forge.storage.clone(), data_dir, snapshot_id, Some(owner))
                    .map_err(|e| e.to_string())?;
            Ok(json!({"layer": workspace.layer()}).to_string())
        }
        "/fabric/layer/write" => {
            let layer_id = str_param(params, "layer_id").ok_or("missing layer_id")?;
            let path = str_param(params, "path").ok_or("missing path")?;
            let content = params
                .get("content")
                .and_then(|v| v.as_str())
                .ok_or("missing content")?;
            let mut workspace = VirtualWorkspace::open(forge.storage.clone(), data_dir, layer_id)
                .map_err(|e| e.to_string())?;
            let expected = match workspace.effective_leaves().get(path) {
                Some(forge_domain::TreeEntry::File { content, .. }) => Some(*content),
                _ => None,
            };
            let written = workspace
                .write_file(path, content.as_bytes(), expected, None)
                .map_err(|e| e.to_string())?;
            Ok(json!({"write": written, "layer": workspace.layer()}).to_string())
        }
        "/fabric/layer/diff" => {
            let layer_id = str_param(params, "layer_id").ok_or("missing layer_id")?;
            let workspace = VirtualWorkspace::open(forge.storage.clone(), data_dir, layer_id)
                .map_err(|e| e.to_string())?;
            let diff = workspace.diff_against_base().map_err(|e| e.to_string())?;
            Ok(json!({"layer": workspace.layer(), "diff": diff}).to_string())
        }
        "/fabric/materialize" => {
            if let Some(candidate_id) = str_param(params, "candidate_id") {
                let materialized = forge
                    .lab()
                    .materialize_candidate(candidate_id)
                    .map_err(|e| e.to_string())?;
                return Ok(json!({"materialized": materialized}).to_string());
            }
            let layer_id =
                str_param(params, "layer_id").ok_or("missing layer_id or candidate_id")?;
            let safe_id = safe_segment(layer_id)?;
            let workspace = VirtualWorkspace::open(forge.storage.clone(), data_dir, layer_id)
                .map_err(|e| e.to_string())?;
            let snapshot = workspace.checkpoint_snapshot().map_err(|e| e.to_string())?;
            let dest = data_dir.join("fabric/materialized").join(safe_id);
            let materializer = Materializer::new(workspace.objects().clone());
            let materialized = materializer
                .materialize_snapshot(snapshot.id.as_str(), &dest)
                .map_err(|e| e.to_string())?;
            Ok(json!({"snapshot": snapshot, "materialized": materialized}).to_string())
        }
        other => Err(format!("unknown engineering route: {other}")),
    }
}
