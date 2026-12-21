use crate::client::RpcClient;
use crate::RuntimeError;
use async_trait::async_trait;
use forge_protocol::tools::{ToolExecuteParams, ToolExecuteResult};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::{Child, Command};

#[async_trait]
pub trait ToolHandler: Send + Sync {
    async fn execute(&self, params: ToolExecuteParams) -> ToolExecuteResult;
}

pub struct RuntimeOptions {
    pub runtime_dir: PathBuf,
    /// Forge-owned Pi configuration directory (models.json/auth.json).
    pub agent_dir: PathBuf,
    pub tool_handler: Arc<dyn ToolHandler>,
    pub stderr_prefix: String,
}

pub struct PiRuntime {
    client: RpcClient,
    child: tokio::sync::Mutex<Child>,
}

impl PiRuntime {
    pub fn new(options: RuntimeOptions) -> Result<Self, RuntimeError> {
        let entry = options.runtime_dir.join("dist/main.js");
        if !entry.exists() {
            return Err(RuntimeError::Process(format!(
                "runtime entry not found: {} (build it with `pnpm --dir runtime/pi build`)",
                entry.display()
            )));
        }
        if let Err(err) = crate::agent_config::ensure_agent_config(&options.agent_dir) {
            eprintln!("[forge] provider config warning: {err}");
        }
        let mut child = Command::new("node")
            .arg(&entry)
            .current_dir(&options.runtime_dir)
            .env("PI_CODING_AGENT_DIR", &options.agent_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()?;

        let stdin = child.stdin.take().expect("piped stdin");
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");

        let handler = options.tool_handler;
        let incoming: crate::client::IncomingHandler = Arc::new(move |method, params| {
            let handler = handler.clone();
            Box::pin(async move {
                match method.as_str() {
                    "tool.execute" => {
                        let params: ToolExecuteParams = serde_json::from_value(params)
                            .map_err(|e| format!("invalid tool.execute params: {e}"))?;
                        let result = handler.execute(params).await;
                        serde_json::to_value(result).map_err(|e| e.to_string())
                    }
                    other => Err(format!("unknown runtime request: {other}")),
                }
            })
        });

        let (client, _events) = RpcClient::start(stdin, stdout, options.stderr_prefix, Some(incoming));

        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                eprintln!("[pi] {line}");
            }
        });

        Ok(Self { client, child: tokio::sync::Mutex::new(child) })
    }

    pub fn client(&self) -> &RpcClient {
        &self.client
    }

    pub fn subscribe(&self) -> tokio::sync::broadcast::Receiver<forge_protocol::runtime::RuntimeEvent> {
        self.client.subscribe()
    }

    /// Graceful shutdown with a bounded wait, then kill the child.
    pub async fn stop(&self) {
        let _ = tokio::time::timeout(Duration::from_secs(2), self.shutdown()).await;
        let mut child = self.child.lock().await;
        let _ = tokio::time::timeout(Duration::from_secs(3), child.wait()).await;
        let _ = child.kill().await;
    }
}
