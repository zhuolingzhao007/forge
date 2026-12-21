//! Lab subject harness: runs a subject runtime (installed/candidate Forge binary,
//! mock, or replay) on an isolated fixture workspace, then scores it with the
//! independent evaluator that lives outside the workspace.

use async_trait::async_trait;
use forge_domain::ForgeError;
use forge_environment::{ProcessSpec, ProcessSupervisor};
use forge_evaluation::{
    CommandIndependentEvaluator, EvaluationOutcome, EvaluationRequest, IndependentEvaluator,
    IndependentFixture,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubjectKind {
    Installed,
    Candidate,
    Mock,
    Replay,
}

#[derive(Debug, Clone)]
pub struct SubjectRequest {
    pub fixture: IndependentFixture,
    pub workspace: PathBuf,
    pub prompt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SubjectExecution {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub stdout_tail: String,
    pub stderr_tail: String,
    #[serde(default)]
    pub self_reported: BTreeMap<String, f64>,
}

#[async_trait]
pub trait SubjectRuntime: Send + Sync {
    fn id(&self) -> &str;
    fn kind(&self) -> SubjectKind;
    async fn run(&self, request: &SubjectRequest) -> Result<SubjectExecution, ForgeError>;
}

fn expand_arg(arg: &str, request: &SubjectRequest) -> String {
    arg.replace("{workspace}", &request.workspace.to_string_lossy())
        .replace("{fixture}", &request.fixture.dir.to_string_lossy())
        .replace("{prompt}", &request.prompt)
}

fn tail(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}

#[derive(Debug, Clone)]
pub struct CommandSubject {
    id: String,
    kind: SubjectKind,
    program: String,
    args: Vec<String>,
    env: BTreeMap<String, String>,
    timeout_secs: u64,
    sandboxed: bool,
}

impl CommandSubject {
    pub fn new(
        id: impl Into<String>,
        kind: SubjectKind,
        program: impl Into<String>,
        args: Vec<String>,
    ) -> Self {
        Self {
            id: id.into(),
            kind,
            program: program.into(),
            args,
            env: BTreeMap::new(),
            timeout_secs: 300,
            sandboxed: false,
        }
    }

    pub fn with_env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.insert(key.into(), value.into());
        self
    }

    pub fn with_timeout(mut self, secs: u64) -> Self {
        self.timeout_secs = secs.max(1);
        self
    }

    /// Run the subject under the macOS Seatbelt sandbox (writes limited to the
    /// fixture workspace, network denied).
    pub fn with_sandbox(mut self, sandboxed: bool) -> Self {
        self.sandboxed = sandboxed;
        self
    }
}

#[async_trait]
impl SubjectRuntime for CommandSubject {
    fn id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> SubjectKind {
        self.kind
    }
    async fn run(&self, request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        let args: Vec<String> = self.args.iter().map(|a| expand_arg(a, request)).collect();
        let (program, args) = if self.sandboxed {
            // Only the workspace is writable/readable; evaluator and fixture
            // source stay outside the subject's readable roots.
            let spec = forge_environment::SandboxSpec::new(vec![request.workspace.clone()]);
            forge_environment::wrap_command(&self.program, &args, &spec)
                .map_err(|e| ForgeError::InvalidInput(e.to_string()))?
        } else {
            (self.program.clone(), args)
        };
        let mut process = ProcessSpec::new(program, args, request.workspace.clone(), self.timeout_secs);
        process.env = self.env.clone();
        let supervisor = ProcessSupervisor::in_memory();
        let started = Instant::now();
        match supervisor.run(process).await {
            Ok(output) => Ok(SubjectExecution {
                success: output.exit_code == Some(0),
                exit_code: output.exit_code,
                duration_ms: output.duration_ms,
                stdout_tail: tail(&output.stdout, 8000),
                stderr_tail: tail(&output.stderr, 8000),
                self_reported: BTreeMap::new(),
            }),
            Err(err) => Ok(SubjectExecution {
                success: false,
                exit_code: None,
                duration_ms: started.elapsed().as_millis() as u64,
                stdout_tail: String::new(),
                stderr_tail: err.to_string(),
                self_reported: BTreeMap::new(),
            }),
        }
    }
}

/// Current/installed Forge binary as subject.
#[derive(Debug, Clone)]
pub struct InstalledForgeSubject(pub CommandSubject);

impl InstalledForgeSubject {
    pub fn new(program: impl Into<String>, args: Vec<String>) -> Self {
        Self(CommandSubject::new("installed-forge", SubjectKind::Installed, program, args).with_sandbox(true))
    }
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.0.id = id.into();
        self
    }
}

#[async_trait]
impl SubjectRuntime for InstalledForgeSubject {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn kind(&self) -> SubjectKind {
        SubjectKind::Installed
    }
    async fn run(&self, request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        self.0.run(request).await
    }
}

/// Built candidate Forge binary as subject.
#[derive(Debug, Clone)]
pub struct CandidateForgeSubject(pub CommandSubject);

impl CandidateForgeSubject {
    pub fn new(program: impl Into<String>, args: Vec<String>) -> Self {
        Self(CommandSubject::new("candidate-forge", SubjectKind::Candidate, program, args).with_sandbox(true))
    }
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.0.id = id.into();
        self
    }
}

#[async_trait]
impl SubjectRuntime for CandidateForgeSubject {
    fn id(&self) -> &str {
        self.0.id()
    }
    fn kind(&self) -> SubjectKind {
        SubjectKind::Candidate
    }
    async fn run(&self, request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        self.0.run(request).await
    }
}

/// Deterministic mock subject: reports execution status without touching the workspace.
#[derive(Debug, Clone)]
pub struct MockSubject {
    id: String,
    success: bool,
    self_reported: BTreeMap<String, f64>,
}

impl MockSubject {
    pub fn new(id: impl Into<String>, success: bool) -> Self {
        Self { id: id.into(), success, self_reported: BTreeMap::new() }
    }
    pub fn with_metric(mut self, key: impl Into<String>, value: f64) -> Self {
        self.self_reported.insert(key.into(), value);
        self
    }
}

#[async_trait]
impl SubjectRuntime for MockSubject {
    fn id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> SubjectKind {
        SubjectKind::Mock
    }
    async fn run(&self, _request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        Ok(SubjectExecution {
            success: self.success,
            exit_code: Some(if self.success { 0 } else { 1 }),
            duration_ms: 0,
            stdout_tail: "mock".into(),
            stderr_tail: String::new(),
            self_reported: self.self_reported.clone(),
        })
    }
}

/// Replays a recorded subject execution (from memory or a JSON file).
#[derive(Debug, Clone)]
pub struct ReplaySubject {
    id: String,
    execution: SubjectExecution,
}

impl ReplaySubject {
    pub fn new(id: impl Into<String>, execution: SubjectExecution) -> Self {
        Self { id: id.into(), execution }
    }
    pub fn from_json(id: impl Into<String>, json: &str) -> Result<Self, ForgeError> {
        let execution: SubjectExecution = serde_json::from_str(json)?;
        Ok(Self::new(id, execution))
    }
    pub fn from_file(id: impl Into<String>, path: &Path) -> Result<Self, ForgeError> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json(id, &text)
    }
}

#[async_trait]
impl SubjectRuntime for ReplaySubject {
    fn id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> SubjectKind {
        SubjectKind::Replay
    }
    async fn run(&self, _request: &SubjectRequest) -> Result<SubjectExecution, ForgeError> {
        Ok(self.execution.clone())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubjectEvaluation {
    pub subject_id: String,
    pub subject_kind: SubjectKind,
    pub fixture_id: String,
    pub fixture_version: String,
    pub execution: SubjectExecution,
    pub outcome: EvaluationOutcome,
    /// Independently measured wall time for the subject invocation.
    pub wall_duration_ms: u64,
    pub self_reported: BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Default)]
pub struct LabHarness;

impl LabHarness {
    /// Run `subject` in `workspace` and score the resulting workspace with the
    /// fixture's independent evaluator. The evaluator directory must stay outside
    /// the workspace.
    pub async fn evaluate(
        &self,
        subject: &dyn SubjectRuntime,
        fixture: &IndependentFixture,
        workspace: &Path,
        prompt: &str,
    ) -> Result<SubjectEvaluation, ForgeError> {
        let workspace = workspace.canonicalize()?;
        let evaluator_dir = fixture.evaluator_dir.canonicalize()?;
        let fixture_dir = fixture.dir.canonicalize()?;
        if workspace == fixture_dir || workspace.starts_with(&fixture_dir) {
            return Err(ForgeError::InvalidInput(
                "subject workspace must be a separate copy, not the fixture directory".into(),
            ));
        }
        if workspace.starts_with(&evaluator_dir) {
            return Err(ForgeError::InvalidInput(
                "subject workspace must not contain the evaluator".into(),
            ));
        }
        let request = SubjectRequest {
            fixture: fixture.clone(),
            workspace: workspace.clone(),
            prompt: prompt.to_string(),
        };
        let started = Instant::now();
        let execution = subject.run(&request).await?;
        let wall_duration_ms = started.elapsed().as_millis() as u64;
        let eval_request = EvaluationRequest {
            fixture: fixture.clone(),
            workspace: workspace.clone(),
            variant_id: subject.id().to_string(),
            prompt: prompt.to_string(),
            execution_success: execution.success,
        };
        let outcome = CommandIndependentEvaluator
            .evaluate(&eval_request)
            .await
            .map_err(ForgeError::Other)?;
        Ok(SubjectEvaluation {
            subject_id: subject.id().to_string(),
            subject_kind: subject.kind(),
            fixture_id: outcome.fixture_id.clone(),
            fixture_version: outcome.fixture_version.clone(),
            execution,
            outcome,
            wall_duration_ms,
            self_reported: BTreeMap::new(),
        })
    }
}

#[cfg(test)]
#[path = "lab_harness_tests.rs"]
mod tests;
