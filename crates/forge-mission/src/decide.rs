use serde_json::Value;

use super::events::{MissionEvent, PlanProposal, RedteamReport, TaskCard, TournamentVariantInput};
use super::judge::ReviewInput;
use super::state::MissionState;

mod collab;
mod gates;
mod lifecycle;
mod tasks;

#[derive(Debug, Clone)]
pub enum Command {
    Create {
        project_id: String,
        title: String,
        objective: String,
        pipeline: Option<String>,
        autonomy: Option<u8>,
        policy: Value,
        budget: Value,
    },
    Start,
    Pause {
        reason: Option<String>,
    },
    Resume,
    Cancel {
        reason: Option<String>,
    },
    OpenGate {
        stage_id: String,
        kind: String,
        name: String,
    },
    DecideGate {
        gate_id: String,
        decision: String,
        result: Option<Value>,
        decided_by: String,
    },
    SubmitReview {
        gate_id: String,
        review: ReviewInput,
        decided_by: String,
    },
    OpenInbox {
        kind: String,
        blocking: bool,
        payload: Value,
    },
    AnswerInbox {
        item_id: String,
        answer: Value,
    },
    AddTasks {
        plan_version: i64,
        tasks: Vec<TaskCard>,
    },
    StartAttempt {
        attempt_id: String,
        run_id: Option<String>,
        snap_start: Option<String>,
    },
    SubmitAttempt {
        attempt_id: String,
        changed_files: Vec<String>,
        summary: String,
        tokens: i64,
        cost_usd: f64,
    },
    AcceptAttempt {
        attempt_id: String,
    },
    RejectAttempt {
        attempt_id: String,
        reason: String,
    },
    FailAttempt {
        attempt_id: String,
        reason: String,
        /// Environment/runtime failure from outside the task's code; never auto-retried as a bug.
        infra: bool,
    },
    SteerAttempt {
        attempt_id: String,
        message: String,
    },
    TakeoverStart {
        attempt_id: String,
    },
    TakeoverEnd {
        attempt_id: String,
        summary: Option<String>,
    },
    Rollback {
        target_stage_id: String,
        reason: Option<String>,
    },
    SendMessage {
        text: String,
        model: Option<String>,
        thinking_level: Option<String>,
        approval_policy: Option<String>,
    },
    FailFollowUp {
        reason: String,
    },
    SetConfirmMode {
        mode: String,
    },
    PostBlackboard {
        kind: String,
        key: String,
        value: Value,
        author: String,
        evidence: Vec<String>,
        expected_version: Option<i64>,
    },
    ProposePlanChange {
        proposal: PlanProposal,
    },
    DecidePlanChange {
        proposal_id: String,
        approved: bool,
        feedback: Option<String>,
    },
    StartTournament {
        task_id: String,
        variants: Vec<TournamentVariantInput>,
        mode: Option<String>,
    },
    JudgeTournament {
        tournament_id: String,
        ranking: Vec<String>,
        rationale: Option<String>,
    },
    SubmitRedteamReport {
        gate_id: String,
        report: RedteamReport,
    },
    RecordAttemptVerification {
        attempt_id: String,
        verification: super::events::AttemptVerification,
    },
    AdoptFork {
        child_id: String,
        snapshot: Value,
    },
    SendTargetedMessage { text: String, from_slot: Option<String>, to_slot: Option<String> },
}

pub fn decide(state: Option<&MissionState>, cmd: &Command) -> Result<Vec<MissionEvent>, String> {
    match cmd {
        Command::Create { .. }
        | Command::Start
        | Command::Pause { .. }
        | Command::Resume
        | Command::Cancel { .. }
        | Command::SendMessage { .. }
        | Command::FailFollowUp { .. }
        | Command::SetConfirmMode { .. } => lifecycle::handle(state, cmd),
        Command::OpenGate { .. }
        | Command::DecideGate { .. }
        | Command::SubmitReview { .. }
        | Command::OpenInbox { .. }
        | Command::AnswerInbox { .. }
        | Command::SubmitRedteamReport { .. } => gates::handle(state, cmd),
        Command::AddTasks { .. }
        | Command::StartAttempt { .. }
        | Command::SubmitAttempt { .. }
        | Command::AcceptAttempt { .. }
        | Command::RejectAttempt { .. }
        | Command::FailAttempt { .. }
        | Command::SteerAttempt { .. }
        | Command::TakeoverStart { .. }
        | Command::TakeoverEnd { .. }
        | Command::Rollback { .. }
        | Command::AdoptFork { .. }
        | Command::RecordAttemptVerification { .. } => tasks::handle(state, cmd),
        Command::PostBlackboard { .. }
        | Command::ProposePlanChange { .. }
        | Command::DecidePlanChange { .. }
        | Command::StartTournament { .. }
        | Command::JudgeTournament { .. } => collab::handle(state, cmd),
        Command::SendTargetedMessage { .. } => crate::org_message::handle(state, cmd),
    }
}
