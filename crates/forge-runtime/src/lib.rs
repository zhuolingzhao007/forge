mod agent_config;
mod client;
pub mod mock;
mod process;
pub mod session;

pub use agent_config::{ensure_agent_config, import_legacy_config, legacy_pi_agent_dir, provider_env_var};
pub use client::{ClientError, RpcClient, SessionEventStream};
pub use forge_protocol::tools::ToolHandler;
pub use process::{PiRuntime, RuntimeOptions};

use forge_protocol::rpc::PROTOCOL_VERSION;
use forge_protocol::runtime::{
    InitializeParams, InitializeResult, ModelInfo, ModelRef, PromptAccepted, PromptImage, PromptParams,
    SessionCreateParams, SessionCreateResult, SessionIdParams,
};
use serde::de::DeserializeOwned;
use serde_json::json;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RuntimeError {
    #[error("runtime process error: {0}")]
    Process(String),
    #[error("runtime rpc error ({code}): {message}")]
    Rpc { code: i32, message: String },
    #[error("runtime request timed out")]
    Timeout,
    #[error("runtime disconnected")]
    Disconnected,
    #[error("invalid runtime response: {0}")]
    Protocol(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

impl From<ClientError> for RuntimeError {
    fn from(err: ClientError) -> Self {
        match err {
            ClientError::Rpc { code, message } => RuntimeError::Rpc { code, message },
            ClientError::Timeout => RuntimeError::Timeout,
            ClientError::Disconnected => RuntimeError::Disconnected,
            ClientError::Protocol(m) => RuntimeError::Protocol(m),
        }
    }
}

impl PiRuntime {
    async fn call<T: DeserializeOwned>(&self, method: &str, params: serde_json::Value) -> Result<T, RuntimeError> {
        let value = self.client().request(method, params).await?;
        serde_json::from_value(value).map_err(|e| RuntimeError::Protocol(e.to_string()))
    }

    pub async fn initialize(&self, client_version: &str) -> Result<InitializeResult, RuntimeError> {
        let params = InitializeParams {
            protocol_version: PROTOCOL_VERSION.into(),
            client: "forge".into(),
            client_version: client_version.into(),
        };
        self.call("runtime.initialize", serde_json::to_value(params).unwrap()).await
    }

    pub async fn health(&self) -> Result<serde_json::Value, RuntimeError> {
        self.call("runtime.health", json!({})).await
    }

    pub async fn models_list(&self) -> Result<Vec<ModelInfo>, RuntimeError> {
        self.call("models.list", json!({})).await
    }

    pub async fn create_session(&self, params: SessionCreateParams) -> Result<SessionCreateResult, RuntimeError> {
        self.call("session.create", serde_json::to_value(params).unwrap()).await
    }

    pub async fn prompt(&self, session_id: &str, invocation_id: &str, message: &str) -> Result<PromptAccepted, RuntimeError> {
        self.prompt_with_images(session_id, invocation_id, message, Vec::new()).await
    }

    pub async fn prompt_with_images(
        &self,
        session_id: &str,
        invocation_id: &str,
        message: &str,
        images: Vec<PromptImage>,
    ) -> Result<PromptAccepted, RuntimeError> {
        let params = PromptParams {
            session_id: session_id.into(),
            invocation_id: invocation_id.into(),
            message: message.into(),
            images,
        };
        self.call("session.prompt", serde_json::to_value(params).unwrap()).await
    }

    pub async fn abort(&self, session_id: &str) -> Result<(), RuntimeError> {
        let params = SessionIdParams { session_id: session_id.into() };
        self.call::<serde_json::Value>("session.abort", serde_json::to_value(params).unwrap())
            .await
            .map(|_| ())
    }

    pub async fn steer(&self, session_id: &str, message: &str) -> Result<bool, RuntimeError> {
        let value: serde_json::Value = self
            .call("session.steer", serde_json::json!({"sessionId": session_id, "message": message}))
            .await?;
        Ok(value.get("steered").and_then(|v| v.as_bool()).unwrap_or(false))
    }

    pub async fn close_session(&self, session_id: &str) -> Result<(), RuntimeError> {
        let params = SessionIdParams { session_id: session_id.into() };
        self.call::<serde_json::Value>("session.close", serde_json::to_value(params).unwrap())
            .await
            .map(|_| ())
    }

    /// Compacts the restored session history into a summary; returns the runtime's
    /// `{summary, firstKeptEntryId, tokensBefore, contextUsage}` payload.
    pub async fn compact_session(
        &self,
        session_id: &str,
        custom_instructions: Option<&str>,
    ) -> Result<serde_json::Value, RuntimeError> {
        // Summarizing a large history is an extra model call; allow more than the default 30s.
        let value = self
            .client()
            .request_with_timeout(
                "session.compact",
                json!({"sessionId": session_id, "customInstructions": custom_instructions}),
                std::time::Duration::from_secs(300),
            )
            .await?;
        Ok(value)
    }

    pub async fn shutdown(&self) -> Result<(), RuntimeError> {
        self.call::<serde_json::Value>("runtime.shutdown", json!({}))
            .await
            .map(|_| ())
    }
}

pub fn model_ref(provider: &str, id: &str) -> Option<ModelRef> {
    if provider.is_empty() || id.is_empty() {
        None
    } else {
        Some(ModelRef { provider: provider.into(), id: id.into() })
    }
}
