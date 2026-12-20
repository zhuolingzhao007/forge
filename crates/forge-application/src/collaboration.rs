//! Team communication services (Forge 2.0 Batch 07): durable mailbox,
//! blackboard, question resolver and structured handoffs.

use forge_domain::*;
use forge_store::Storage;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default)]
pub struct AskOptions {
    pub max_depth: Option<u32>,
    pub max_pending: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum AskOutcome {
    Answered {
        answer: String,
        source: String,
        #[serde(default)]
        message_id: Option<String>,
    },
    Queued {
        message_id: String,
        question_id: String,
        recipient: String,
    },
    Escalated {
        question_id: String,
        reason: String,
    },
}

#[derive(Clone)]
pub struct TeamCollaborationService {
    storage: Arc<Storage>,
}

impl TeamCollaborationService {
    pub fn new(storage: Arc<Storage>) -> Self {
        Self { storage }
    }

    pub fn deliver_message(
        &self,
        recipient: &str,
        sender: &str,
        priority: i32,
        payload: &AgentMessagePayload,
    ) -> Result<MailboxMessage, ForgeError> {
        self.deliver_message_with_id(&format!("msg-{}", uuid::Uuid::new_v4()), recipient, sender, priority, payload)
    }

    pub fn deliver_message_with_id(
        &self,
        message_id: &str,
        recipient: &str,
        sender: &str,
        priority: i32,
        payload: &AgentMessagePayload,
    ) -> Result<MailboxMessage, ForgeError> {
        if recipient.trim().is_empty() || sender.trim().is_empty() {
            return Err(ForgeError::InvalidInput("mailbox recipient and sender are required".into()));
        }
        if message_id.trim().is_empty() {
            return Err(ForgeError::InvalidInput("mailbox message id cannot be empty".into()));
        }
        Ok(self
            .storage
            .deliver_mailbox_message(recipient.trim(), message_id.trim(), sender.trim(), priority, payload)?)
    }

    pub fn inbox(
        &self,
        recipient: &str,
        include_consumed: bool,
        limit: usize,
    ) -> Result<Vec<MailboxMessage>, ForgeError> {
        Ok(self.storage.list_mailbox(recipient, include_consumed, limit)?)
    }

    pub fn consume(&self, recipient: &str, message_id: &str) -> Result<bool, ForgeError> {
        Ok(self.storage.consume_mailbox_message(recipient, message_id, now_millis())?)
    }

    pub fn pending_question_count(&self, recipient: &str) -> Result<usize, ForgeError> {
        let messages = self.storage.list_mailbox(recipient, false, 500)?;
        Ok(messages
            .iter()
            .filter(|m| matches!(m.payload, AgentMessagePayload::Question { .. }))
            .count())
    }

    pub fn post_entry(
        &self,
        team_instance_id: &str,
        key: &str,
        kind: BlackboardEntryKind,
        payload: Value,
        author: Option<&str>,
    ) -> Result<BlackboardEntry, ForgeError> {
        let key = key.trim();
        if key.is_empty() {
            return Err(ForgeError::InvalidInput("blackboard key cannot be empty".into()));
        }
        if self.storage.get_team_instance(team_instance_id)?.is_none() {
            return Err(ForgeError::InvalidInput(format!(
                "team instance not found: {team_instance_id}"
            )));
        }
        Ok(self
            .storage
            .put_blackboard_entry(team_instance_id, key, kind, &payload, author)?)
    }

    pub fn latest_entry(&self, team_instance_id: &str, key: &str) -> Result<Option<BlackboardEntry>, ForgeError> {
        Ok(self.storage.get_blackboard_entry(team_instance_id, key)?)
    }

    pub fn entries(
        &self,
        team_instance_id: &str,
        prefix: &str,
        limit: usize,
    ) -> Result<Vec<BlackboardEntry>, ForgeError> {
        Ok(self.storage.list_blackboard_entries(team_instance_id, prefix, limit)?)
    }

    fn communication_policy(&self, team_instance_id: &str) -> Result<CommunicationPolicy, ForgeError> {
        let Some(instance) = self.storage.get_team_instance(team_instance_id)? else {
            return Ok(CommunicationPolicy::default());
        };
        if let (Some(team_id), Some(rev)) = (&instance.team_id, instance.team_revision) {
            if let Some(revision) = self.storage.get_team_revision(team_id.as_str(), rev)? {
                return Ok(revision.communication_policy);
            }
        }
        Ok(CommunicationPolicy::default())
    }

    fn blackboard_answer(entry: &BlackboardEntry) -> String {
        if let Some(answer) = entry.payload.get("answer").and_then(|v| v.as_str()) {
            return answer.to_string();
        }
        match &entry.payload {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    }

    /// Resolve a question using contracts/decisions/facts/existing answers before
    /// delivering it to another agent's durable mailbox.
    #[allow(clippy::too_many_arguments)]
    pub fn ask(
        &self,
        team_instance_id: &str,
        from: &str,
        to: &str,
        question_id: Option<&str>,
        subject: &str,
        question: &str,
        contract_key: Option<&str>,
        depth: u32,
        options: &AskOptions,
    ) -> Result<AskOutcome, ForgeError> {
        let _ = self.storage.get_team_instance(team_instance_id)?.ok_or_else(|| {
            ForgeError::InvalidInput(format!("team instance not found: {team_instance_id}"))
        })?;
        let question_id = question_id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("q-{}", uuid::Uuid::new_v4()));
        let question = question.trim();
        if question.is_empty() {
            return Err(ForgeError::InvalidInput("question cannot be empty".into()));
        }
        let policy = self.communication_policy(team_instance_id)?;
        let max_depth = options.max_depth.unwrap_or(policy.max_question_depth);

        // 1. Contract / blackboard entry: `contract.<key>` (or the raw key/answer key).
        let mut candidate_keys: Vec<String> = Vec::new();
        if let Some(key) = contract_key.map(|s| s.trim()).filter(|s| !s.is_empty()) {
            candidate_keys.push(key.to_string());
            if !key.starts_with("contract.") {
                candidate_keys.insert(0, format!("contract.{key}"));
            }
        }
        candidate_keys.push(format!("answer.{question_id}"));
        candidate_keys.push(question_id.clone());
        for key in &candidate_keys {
            if key.starts_with("answer.") || !key.starts_with("contract.") {
                // Only answer/decision/fact keys are generic fallbacks; contract keys are always checked.
                if !matches!(
                    key.split('.').next().unwrap_or(""),
                    "contract" | "answer" | "decision" | "fact"
                ) {
                    continue;
                }
            }
            if let Some(entry) = self.latest_entry(team_instance_id, key)? {
                return Ok(AskOutcome::Answered {
                    answer: Self::blackboard_answer(&entry),
                    source: format!("blackboard:{key}@rev{}", entry.revision),
                    message_id: None,
                });
            }
        }

        // 2. Existing answer in the mailbox for this question id.
        for message in self.storage.list_all_mailbox(1000)? {
            if let AgentMessagePayload::Answer { question_id: qid, answer, .. } = &message.payload {
                if qid == &question_id {
                    return Ok(AskOutcome::Answered {
                        answer: answer.clone(),
                        source: format!("mailbox:{}:{}", message.sender_id, message.message_id),
                        message_id: Some(message.message_id),
                    });
                }
            }
        }

        // 3. Loop / depth guards.
        if depth >= max_depth {
            return Ok(AskOutcome::Escalated {
                question_id,
                reason: format!(
                    "question depth limit reached ({depth} >= {max_depth}); resolve via contract, decision or human escalation"
                ),
            });
        }
        let max_pending = options.max_pending.unwrap_or(policy.max_pending_questions_per_agent);
        let pending = self.pending_question_count(to)?;
        if pending as u32 >= max_pending {
            return Ok(AskOutcome::Escalated {
                question_id,
                reason: format!(
                    "recipient '{to}' has {pending} pending questions (limit {max_pending})"
                ),
            });
        }

        // 4. Deliver as a durable Question message.
        let payload = AgentMessagePayload::Question {
            question_id: question_id.clone(),
            subject: subject.trim().to_string(),
            question: question.to_string(),
            references: contract_key.map(|k| vec![k.to_string()]).unwrap_or_default(),
            depth,
        };
        let message = self.deliver_message(to, from, 0, &payload)?;
        Ok(AskOutcome::Queued {
            message_id: message.message_id,
            question_id,
            recipient: to.to_string(),
        })
    }

    pub fn answer(
        &self,
        from: &str,
        to: &str,
        question_id: &str,
        answer: &str,
        evidence: Vec<String>,
    ) -> Result<MailboxMessage, ForgeError> {
        if question_id.trim().is_empty() || answer.trim().is_empty() {
            return Err(ForgeError::InvalidInput("question id and answer are required".into()));
        }
        self.deliver_message(
            to,
            from,
            0,
            &AgentMessagePayload::Answer {
                question_id: question_id.to_string(),
                answer: answer.to_string(),
                evidence,
            },
        )
    }

    pub fn record_handoff(
        &self,
        team_instance_id: &str,
        mut handoff: Handoff,
    ) -> Result<StoredHandoff, ForgeError> {
        if self.storage.get_team_instance(team_instance_id)?.is_none() {
            return Err(ForgeError::InvalidInput(format!(
                "team instance not found: {team_instance_id}"
            )));
        }
        if handoff.created_at == 0 {
            handoff.created_at = now_millis();
        }
        Ok(self.storage.insert_team_handoff(team_instance_id, &handoff)?)
    }

    pub fn latest_handoff(&self, team_instance_id: &str) -> Result<Option<StoredHandoff>, ForgeError> {
        Ok(self.storage.latest_team_handoff(team_instance_id)?)
    }
}

#[cfg(test)]
#[path = "collaboration_tests.rs"]
mod tests;
