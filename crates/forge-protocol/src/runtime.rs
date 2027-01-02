use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeParams {
    pub protocol_version: String,
    pub client: String,
    pub client_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InitializeResult {
    pub protocol_version: String,
    pub runtime: String,
    pub sdk_version: String,
    pub capabilities: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ModelRef {
    pub provider: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPersistence {
    pub mode: String,
    #[serde(default)]
    pub directory: Option<String>,
    #[serde(default)]
    pub restore: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomToolSchema {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub parameters: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCreateParams {
    pub session_id: String,
    pub workspace_id: String,
    pub cwd: String,
    pub system_prompt: String,
    #[serde(default)]
    pub model: Option<ModelRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking_level: Option<String>,
    #[serde(default)]
    pub skills: Vec<String>,
    #[serde(default)]
    pub tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_tools: Vec<CustomToolSchema>,
    #[serde(default)]
    pub persistence: Option<SessionPersistence>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCreateResult {
    pub session_id: String,
    pub model: Option<ModelRef>,
    #[serde(default)]
    pub session_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptImage {
    pub data: String,
    pub mime_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptParams {
    pub session_id: String,
    pub invocation_id: String,
    pub message: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<PromptImage>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PromptAccepted {
    pub accepted: bool,
    pub invocation_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionIdParams {
    pub session_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    pub provider: String,
    pub id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeEvent {
    pub method: String,
    pub params: Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(thinking_level: Option<&str>) -> SessionCreateParams {
        SessionCreateParams {
            session_id: "s1".into(),
            workspace_id: "w1".into(),
            cwd: "/tmp".into(),
            system_prompt: "p".into(),
            model: None,
            thinking_level: thinking_level.map(str::to_string),
            skills: vec![],
            tools: vec![],
            custom_tools: vec![],
            persistence: None,
        }
    }

    #[test]
    fn session_create_serializes_thinking_level_as_camel_case() {
        let value = serde_json::to_value(params(Some("high"))).unwrap();
        assert_eq!(value["thinkingLevel"], "high");
        assert!(value.get("thinking_level").is_none());

        let omitted = serde_json::to_value(params(None)).unwrap();
        assert!(omitted.get("thinkingLevel").is_none());

        let parsed: SessionCreateParams = serde_json::from_value(serde_json::json!({
            "sessionId": "s1", "workspaceId": "w1", "cwd": "/tmp", "systemPrompt": "p",
            "thinkingLevel": "low", "skills": [], "tools": []
        }))
        .unwrap();
        assert_eq!(parsed.thinking_level.as_deref(), Some("low"));
    }
}
