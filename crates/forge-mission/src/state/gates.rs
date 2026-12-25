use serde_json::Value;

use crate::events::MissionEvent;

use super::{
    BlackboardEntry, FindingState, GateState, InboxState, MissionState, RegressionTestState,
    TriageRecord,
};

pub(super) fn apply(state: &mut MissionState, event: &MissionEvent, ts: i64) {
    match event {
        MissionEvent::GateOpened { gate } => {
            state.gates.push(GateState {
                id: gate.id.clone(),
                stage_id: gate.stage_id.clone(),
                seq: gate.seq,
                kind: gate.kind.clone(),
                name: gate.name.clone(),
                status: "pending".to_string(),
                attempt: 0,
                result: Value::Null,
                decided_by: None,
            });
        }
        MissionEvent::GateWaitingHuman { gate_id } => {
            if let Some(g) = state.gates.iter_mut().find(|g| &g.id == gate_id) {
                g.status = "waiting_human".to_string();
            }
        }
        MissionEvent::GateWaitingReview { gate_id } => {
            if let Some(g) = state.gates.iter_mut().find(|g| &g.id == gate_id) {
                g.status = "waiting_review".to_string();
            }
        }
        MissionEvent::GateFinished {
            gate_id,
            status,
            result,
            decided_by,
        } => {
            if status == "passed" {
                if let Some(gate) = state.gates.iter().find(|g| &g.id == gate_id) {
                    if gate.name == "plan_approval" {
                        let auto = result
                            .as_ref()
                            .and_then(|r| r.get("autoApproved"))
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false)
                            || result
                                .as_ref()
                                .and_then(|r| r.get("autoApprovedByPolicy"))
                                .is_some()
                            || result
                                .as_ref()
                                .and_then(|r| r.get("revised"))
                                .and_then(|v| v.as_bool())
                                .unwrap_or(false);
                        if !auto {
                            state.has_user_approved_plan = true;
                        }
                    }
                }
            }
            if let Some(gate) = state.gates.iter_mut().find(|g| &g.id == gate_id) {
                if gate.status == "failed" {
                    gate.attempt += 1;
                }
                gate.status = status.clone();
                gate.result = result.clone().unwrap_or(Value::Null);
                gate.decided_by = decided_by.clone();
            }
        }
        MissionEvent::InboxOpened { item } => {
            if state.inbox.iter().any(|i| i.id == item.id) {
                return;
            }
            state.inbox.push(InboxState {
                id: item.id.clone(),
                kind: item.kind.clone(),
                blocking: item.blocking,
                payload: item.payload.clone(),
                status: "open".to_string(),
                answer: None,
                created_at: ts,
                answered_at: None,
            });
        }
        MissionEvent::InboxAnswered { item_id, answer } => {
            if let Some(item) = state.inbox.iter_mut().find(|i| &i.id == item_id) {
                item.status = "answered".to_string();
                item.answer = Some(answer.clone());
                item.answered_at = Some(ts);
            }
        }
        MissionEvent::BbPosted { entry } => {
            state.blackboard.push(BlackboardEntry {
                id: entry.id.clone(),
                kind: entry.kind.clone(),
                key: entry.key.clone(),
                version: entry.version,
                status: "active".to_string(),
                value: entry.value.clone(),
                author: entry.author.clone(),
                evidence: entry.evidence.clone(),
                ts,
                superseded_by: None,
            });
        }
        MissionEvent::BbSuperseded {
            entry_id,
            superseded_by,
        } => {
            if let Some(entry) = state.blackboard.iter_mut().find(|e| &e.id == entry_id) {
                entry.status = "superseded".to_string();
                entry.superseded_by = Some(superseded_by.clone());
            }
        }
        MissionEvent::TriageRecorded {
            task_id,
            attempt_id,
            category,
            confidence,
            action,
            signature,
            repro,
        } => {
            let id = format!("triage-{}", state.triage.len() + 1);
            state.triage.push(TriageRecord {
                id,
                task_id: task_id.clone(),
                attempt_id: attempt_id.clone(),
                category: category.clone(),
                confidence: *confidence,
                action: action.clone(),
                signature: signature.clone(),
                repro: repro.clone(),
                created_at: ts,
            });
        }
        MissionEvent::FindingOpened { finding } => {
            state.findings.push(FindingState {
                id: finding.id.clone(),
                source: finding.source.clone(),
                category: finding.category.clone(),
                severity: finding.severity.clone(),
                target: finding.target.clone(),
                message: finding.message.clone(),
                evidence: finding.evidence.clone(),
                status: "open".into(),
                created_at: ts,
            });
        }
        MissionEvent::RegressionTestAdded { test } => {
            state.regression_tests.push(RegressionTestState {
                id: test.id.clone(),
                attack_id: test.attack_id.clone(),
                task_id: test.task_id.clone(),
                kind: test.kind.clone(),
                repro: test.repro.clone(),
                created_at: ts,
            });
        }
        _ => unreachable!("state::gates::apply called with non-matching event"),
    }
}
