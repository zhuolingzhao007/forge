use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[async_trait]
pub trait ToolHandler: Send + Sync {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult;
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecuteParams {
    pub session_id: String,
    pub invocation_id: String,
    pub tool_call_id: String,
    pub name: String,
    #[serde(default)]
    pub arguments: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolContent {
    #[serde(rename = "type")]
    pub kind: String,
    pub text: String,
    /// Optional base64 payload for image content parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolExecuteResult {
    pub success: bool,
    #[serde(default)]
    pub content: Vec<ToolContent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ToolError>,
    #[serde(default)]
    pub metadata: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolError {
    pub code: String,
    pub message: String,
}

impl ToolExecuteResult {
    pub fn text(text: impl Into<String>, metadata: Value) -> Self {
        Self {
            success: true,
            content: vec![ToolContent {
                kind: "text".into(),
                text: text.into(),
                data: None,
                mime_type: None,
            }],
            error: None,
            metadata,
        }
    }

    pub fn failure(code: &str, message: impl Into<String>) -> Self {
        Self {
            success: false,
            content: vec![],
            error: Some(ToolError {
                code: code.into(),
                message: message.into(),
            }),
            metadata: Value::Null,
        }
    }
}
