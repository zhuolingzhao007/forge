use async_trait::async_trait;
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct ApprovalRequest {
    pub tool: String,
    pub path: Option<String>,
    pub summary: String,
    pub run_id: Option<String>,
    pub detail: Option<String>,
}

#[async_trait]
pub trait ApprovalGate: Send + Sync {
    async fn approve(&self, request: &ApprovalRequest) -> bool;
}

/// Synchronous last-moment write check (e.g. mission paused / attempt aborted).
/// Called immediately before approval and file mutation for every policy.
pub trait WriteGuard: Send + Sync {
    fn check_write(&self, tool: &str, path: &str) -> Result<(), String>;
}

#[derive(Clone)]
pub enum WritePolicy {
    Allow,
    Deny,
    Ask(Arc<dyn ApprovalGate>),
}

/// Command execution sandbox tiers layered on top of approval policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SandboxTier {
    Off,
    Workspace,
    Strict,
}

impl SandboxTier {
    pub fn parse(raw: &str) -> Self {
        match raw.trim() {
            "off" => Self::Off,
            "strict" => Self::Strict,
            _ => Self::Workspace,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Workspace => "workspace",
            Self::Strict => "strict",
        }
    }
}

/// Structured clarification request from the model to the interactive user.
pub struct UserQuestionRequest {
    pub question: String,
    pub options: Vec<String>,
    pub allow_free_text: bool,
    pub run_id: Option<String>,
}

#[async_trait]
pub trait UserQuestionGate: Send + Sync {
    async fn ask(&self, request: &UserQuestionRequest) -> String;
}

/// User decision on a submitted plan (approve, or reject with optional feedback).
#[derive(Debug, Clone)]
pub struct PlanDecision {
    pub approved: bool,
    pub feedback: String,
}

#[async_trait]
pub trait PlanApprovalGate: Send + Sync {
    async fn review(&self, plan: &Value, run_id: Option<&str>) -> PlanDecision;

    /// The revision is durable before a host can hand off its execution.
    async fn after_approval(
        &self,
        _plan: &forge_domain::planning::ProposedPlan,
        _revision: i64,
    ) -> Result<Option<Value>, String> {
        Ok(None)
    }

    fn tools_closed(&self) -> bool {
        false
    }
}
