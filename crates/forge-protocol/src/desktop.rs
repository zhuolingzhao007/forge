//! Wire contracts for desktop requests. TypeScript generation runs only in tests.
use crate::runtime::ModelRef;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub fn decode<T: serde::de::DeserializeOwned>(params: &serde_json::Value) -> Result<T, String> {
    T::deserialize(params).map_err(|err| err.to_string())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RunAttachment {
    pub name: String,
    #[serde(default)]
    #[cfg_attr(test, ts(type = "\"file\" | \"image\""))]
    pub kind: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub size: usize,
    pub data_base64: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub enum ExecutionMode {
    Auto,
    Single,
    Team,
}

/// A plan is always reloaded from the originating thread, never supplied by the client.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct PlanSource {
    pub run_id: String,
    pub revision: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct RunRequest {
    pub project_id: Option<String>,
    pub workspace: String,
    #[serde(default)]
    pub prompt: String,
    #[cfg_attr(test, ts(optional = nullable))]
    pub model: Option<ModelRef>,
    pub thread_id: Option<String>,
    pub approval_policy: Option<String>,
    pub thinking_level: Option<String>,
    pub agent: Option<String>,
    pub skills: Option<Vec<String>>,
    pub context_prefix: Option<String>,
    pub attachments: Option<Vec<RunAttachment>>,
    pub execution_mode: Option<ExecutionMode>,
    pub pipeline: Option<String>,
    pub confirm_mode: Option<String>,
    pub plan_source: Option<PlanSource>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RunResponse {
    pub run_id: String,
    pub thread_id: String,
    pub session_id: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct RunIdRequest {
    pub run_id: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct ApproveRequest {
    pub id: String,
    #[serde(default)]
    pub allow: bool,
    pub remember: Option<bool>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AnswerRequest {
    pub id: String,
    #[serde(default)]
    pub answer: String,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct PlanDecisionRequest {
    pub id: String,
    #[serde(default)]
    pub approved: bool,
    pub feedback: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct LiveQuery {
    pub run_ids: Option<HashSet<String>>,
    pub since: Option<HashMap<String, u64>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct MissionListRequest {
    pub project_id: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct MissionDetailRequest {
    #[serde(alias = "missionId")]
    pub id: String,
    pub since_seq: Option<i64>,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct MissionEventsRequest {
    #[serde(alias = "missionId")]
    pub id: String,
    #[serde(default)]
    pub since: i64,
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct MissionTraceRequest {
    pub id: String,
    #[serde(default)]
    pub since: i64,
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SyncVersion {
    pub epoch: String,
    pub runs: u64,
    pub mission: u64,
    pub trace: u64,
    #[serde(default)]
    #[cfg_attr(test, ts(optional))]
    pub project: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(optional_fields))]
pub struct SyncWaitRequest {
    pub since: Option<SyncVersion>,
    pub runs: bool,
    pub mission: bool,
    pub project: Option<bool>,
    pub wait_ms: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SyncWaitResponse {
    pub version: SyncVersion,
    pub timed_out: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph::{
        CodeMapEdge, CodeMapEdgeKind, CodeMapExternalRef, CodeMapNode, CodeMapNodeKind,
        CodeMapRequest, CodeMapResponse, CodeMapSummaryItem, CodeMapSummaryRequest,
        CodeMapSummaryResponse, FileSymbolsRequest, FileSymbolsResponse, GraphFreshness,
        GraphSearchRequest, GraphSearchResponse, QueryMetadata, SymbolInfo,
    };
    use crate::project::*;
    use std::path::Path;
    use ts_rs::{Config, TS};

    #[test]
    fn desktop_requests_keep_legacy_defaults_and_wire_names() {
        use serde_json::json;
        let request: RunRequest = decode(&json!({
            "workspace": "/tmp/project", "threadId": "thread", "model": null,
            "attachments": [{"name": "note", "dataBase64": "YQ=="}]
        }))
        .unwrap();
        assert_eq!(request.thread_id.as_deref(), Some("thread"));
        assert_eq!(request.attachments.unwrap()[0].data_base64, "YQ==");
        let response = RunResponse {
            run_id: "r".into(),
            thread_id: "t".into(),
            session_id: "s".into(),
        };
        assert_eq!(
            serde_json::to_value(response).unwrap(),
            json!({"runId":"r", "threadId":"t", "sessionId":"s"})
        );
        let legacy = json!({"missionId": "m", "sinceSeq": 9});
        let detail: MissionDetailRequest = decode(&legacy).unwrap();
        assert_eq!((detail.id.as_str(), detail.since_seq), ("m", Some(9)));
        let events: MissionEventsRequest = decode(&legacy).unwrap();
        assert_eq!((events.id.as_str(), events.since), ("m", 0));
        assert!(!decode::<ApproveRequest>(&json!({"id":"a"})).unwrap().allow);
        assert!(decode::<ApproveRequest>(&json!({"id":"a","allow":"yes"})).is_err());
    }

    #[test]
    fn desktop_bindings() {
        let config = Config::new().with_large_int("number");
        let declarations = [
            ModelRef::decl(&config),
            RunAttachment::decl(&config),
            ExecutionMode::decl(&config),
            PlanSource::decl(&config),
            RunRequest::decl(&config),
            RunResponse::decl(&config),
            RunIdRequest::decl(&config),
            ApproveRequest::decl(&config),
            AnswerRequest::decl(&config),
            PlanDecisionRequest::decl(&config),
            LiveQuery::decl(&config),
            MissionListRequest::decl(&config),
            MissionDetailRequest::decl(&config),
            MissionEventsRequest::decl(&config),
            MissionTraceRequest::decl(&config),
            SyncVersion::decl(&config),
            SyncWaitRequest::decl(&config),
            SyncWaitResponse::decl(&config),
            GraphFreshness::decl(&config),
            QueryMetadata::decl(&config),
            SymbolInfo::decl(&config),
            GraphSearchRequest::decl(&config),
            GraphSearchResponse::decl(&config),
            ProjectProvider::decl(&config),
            ProjectPhase::decl(&config),
            ProjectAction::decl(&config),
            ProjectPrepareRequest::decl(&config),
            ProjectStatusRequest::decl(&config),
            ProjectRebindRequest::decl(&config),
            ProjectRemovalMode::decl(&config),
            ProjectRemoveRequest::decl(&config),
            ProjectRemoveResult::decl(&config),
            ProjectModule::decl(&config),
            ProjectRule::decl(&config),
            ProjectCommand::decl(&config),
            ProjectOverview::decl(&config),
            ProjectAnalyzeRequest::decl(&config),
            ProjectAnalysis::decl(&config),
            ProjectRuleTarget::decl(&config),
            ProjectRuleRequest::decl(&config),
            ProjectRuleApplyRequest::decl(&config),
            ProjectRulePreview::decl(&config),
            CodeMapNodeKind::decl(&config),
            CodeMapEdgeKind::decl(&config),
            CodeMapExternalRef::decl(&config),
            CodeMapNode::decl(&config),
            CodeMapEdge::decl(&config),
            CodeMapResponse::decl(&config),
            CodeMapRequest::decl(&config),
            CodeMapSummaryItem::decl(&config),
            CodeMapSummaryResponse::decl(&config),
            CodeMapSummaryRequest::decl(&config),
            FileSymbolsRequest::decl(&config),
            FileSymbolsResponse::decl(&config),
        ];
        let mut source = String::from("// Generated from forge-protocol. Regenerate with FORGE_UPDATE_BINDINGS=1 cargo test -p forge-protocol desktop_bindings\n");
        for declaration in declarations {
            source.push_str(&format!("export {declaration}\n"));
        }
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../apps/desktop/ui/src/api/generated.ts");
        if std::env::var("FORGE_UPDATE_BINDINGS").as_deref() == Ok("1") {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, &source).unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            source,
            "Run FORGE_UPDATE_BINDINGS=1 cargo test -p forge-protocol desktop_bindings"
        );
    }
}
