use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OrgEdgeKind {
    Report,
    Chat,
    ReviewPr,
    Land,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgEdge {
    pub from_slot: String,
    pub to_slot: String,
    pub kind: OrgEdgeKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotModel {
    pub provider: String,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SlotOverrides {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<SlotModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrgLandingPolicy {
    pub mode: String,
    pub approval: String,
    pub target_branch: Option<String>,
    pub allow_push: bool,
}

impl Default for OrgLandingPolicy {
    fn default() -> Self {
        Self {
            mode: "workspaceFiles".into(),
            approval: "auto".into(),
            target_branch: None,
            allow_push: false,
        }
    }
}
