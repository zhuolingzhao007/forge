//! Memory layer logic: injection policy/facets, relevance selection, compiled
//! playbooks, on-demand search and citation tracking.

use crate::KnowledgeService;
use forge_domain::*;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Task context used to rank and filter memory at prompt assembly time.
#[derive(Debug, Clone, Default)]
pub struct MemoryBriefOptions<'a> {
    pub query: &'a str,
    pub agent: Option<&'a str>,
    pub skills: &'a [String],
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MemoryHit {
    pub id: String,
    /// "knowledge" | "experience"
    pub kind: String,
    /// Knowledge kind (`fact`/`convention`/...) or "experience".
    pub subtype: String,
    pub title: String,
    pub content: String,
    #[serde(default)]
    pub confidence: Option<f32>,
    #[serde(default)]
    pub occurrences: Option<u32>,
    #[serde(default)]
    pub applied_count: u32,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub policy: Option<String>,
    pub score: f32,
}

pub fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

/// Lowercased alphanumeric-only form used to detect duplicate rules.
fn normalize_rule(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Split a query into searchable terms: ASCII words plus CJK bigrams.
fn query_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for token in query.split(|c: char| {
        c.is_whitespace()
            || "，。、；：:,.;!?\"'()（）[]{}<>/\\|`~@#$%^&*+=_-".contains(c)
    }) {
        if token.is_empty() {
            continue;
        }
        if token.chars().all(|c| c.is_ascii_alphanumeric()) {
            if token.len() >= 2 {
                terms.push(token.to_lowercase());
            }
        } else {
            let chars: Vec<char> = token.chars().collect();
            if chars.len() <= 2 {
                terms.push(token.to_lowercase());
            } else {
                for pair in chars.windows(2) {
                    terms.push(pair.iter().collect::<String>());
                }
            }
        }
    }
    terms.sort();
    terms.dedup();
    terms
}

fn relevance_score(terms: &[String], haystack: &str) -> f32 {
    if terms.is_empty() {
        return 0.0;
    }
    let lower = haystack.to_lowercase();
    let hits = terms.iter().filter(|term| lower.contains(term.as_str())).count();
    hits as f32 / terms.len() as f32
}

/// Structured trigger facets: `{"when":{"agent":..,"skills":[..],"paths":[..],"keywords":[..]}}`.
/// Missing/empty facets match every task.
fn facets_match(facets_json: &str, opts: &MemoryBriefOptions) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(facets_json) else {
        return true;
    };
    let Some(when) = value.get("when").filter(|w| w.is_object()) else {
        return true;
    };
    if let Some(agent) = when.get("agent").and_then(|v| v.as_str()) {
        if opts.agent.map(|current| current != agent).unwrap_or(true) {
            return false;
        }
    }
    let query = opts.query.to_lowercase();
    for key in ["skills", "paths", "keywords"] {
        let Some(values) = when.get(key).and_then(|v| v.as_array()) else {
            continue;
        };
        let needed: Vec<&str> = values.iter().filter_map(|v| v.as_str()).collect();
        if needed.is_empty() {
            continue;
        }
        let matched = match key {
            "skills" => needed.iter().any(|skill| opts.skills.iter().any(|s| s == skill)),
            _ => needed.iter().any(|value| query.contains(&value.to_lowercase())),
        };
        if !matched {
            return false;
        }
    }
    true
}

/// Whether an experience should take part in prompt injection at all.
/// `pinned` always injects; `muted` never; `auto` follows the learning status.
pub fn experience_is_injected(exp: &Experience) -> bool {
    if exp.policy == "muted" {
        return false;
    }
    exp.policy == "pinned" || matches!(exp.status, ExperienceStatus::Active | ExperienceStatus::Promoted)
}

fn playbook_section(exp: &Experience) -> &'static str {
    let scope: Value = serde_json::from_str(&exp.scope_json).unwrap_or(Value::Null);
    let obs = scope.get("observation_kind").and_then(|v| v.as_str()).unwrap_or("");
    match obs {
        "repeated_file_read" | "excessive_context" | "context_overflow" | "excessive_model_requests" => {
            "读取与上下文"
        }
        "repeated_command" | "repeated_probe" | "missing_tool" | "missing_capability"
        | "resource_wait" | "build_contention" => "命令与工具",
        "repeated_diagnostic" | "failed_correction" | "regression" | "user_rejected_change" => "编辑与验证",
        "" => {
            if exp.title.contains("编辑") || exp.rule.contains("expected_hash") || exp.rule.contains("验证") {
                "编辑与验证"
            } else if exp.rule.contains("命令") {
                "命令与工具"
            } else if exp.rule.contains("读取") || exp.rule.contains("整读") {
                "读取与上下文"
            } else {
                "通用约定"
            }
        }
        _ => "通用约定",
    }
}

/// Deterministic compiler: active/pinned experiences → a compact Markdown
/// playbook grouped into sections, deduplicated by normalized rule. Returns
/// `(content, source_experience_ids)`.
pub fn compile_playbook(experiences: &[Experience]) -> (String, Vec<String>) {
    const ORDER: [&str; 5] = ["读取与上下文", "命令与工具", "编辑与验证", "协作与沟通", "通用约定"];
    let mut buckets: std::collections::BTreeMap<&'static str, Vec<String>> = std::collections::BTreeMap::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut source_ids: Vec<String> = Vec::new();
    for exp in experiences {
        if !experience_is_injected(exp) {
            continue;
        }
        let normalized = normalize_rule(&exp.rule);
        if normalized.is_empty() || !seen.insert(normalized) {
            continue;
        }
        buckets
            .entry(playbook_section(exp))
            .or_default()
            .push(exp.rule.trim().to_string());
        source_ids.push(exp.id.clone());
    }
    let mut out = String::new();
    for section in ORDER {
        if let Some(rules) = buckets.get(section) {
            out.push_str(&format!("## {section}\n"));
            for rule in rules {
                out.push_str(&format!("- {rule}\n"));
            }
            out.push('\n');
        }
    }
    (out.trim().to_string(), source_ids)
}

impl KnowledgeService {
    pub fn set_experience_policy(&self, id: &str, policy: &str) -> Result<bool, ForgeError> {
        if !matches!(policy, "auto" | "pinned" | "muted") {
            return Err(ForgeError::InvalidInput(format!(
                "unsupported experience policy: {policy}"
            )));
        }
        Ok(self.storage.set_experience_policy(id, policy)?)
    }

    pub fn set_experience_facets(&self, id: &str, facets: &Value) -> Result<bool, ForgeError> {
        Ok(self.storage.set_experience_facets(id, &facets.to_string())?)
    }

    /// Currently active compiled playbook for a project (via the evolution
    /// active revision pointer), if any.
    pub fn active_playbook(&self, project_id: &str) -> Result<Option<PlaybookRevision>, ForgeError> {
        let Some(pointer) = self
            .storage
            .latest_active_revision_for_target(EvolutionTargetKind::Playbook.as_str(), project_id)?
        else {
            return Ok(None);
        };
        if pointer.active_revision == 0 {
            return Ok(None);
        }
        Ok(self.storage.get_playbook_revision(project_id, pointer.active_revision)?)
    }

    fn select_knowledge(
        &self,
        project_id: Option<&str>,
        max_items: usize,
        opts: &MemoryBriefOptions,
    ) -> Result<(Vec<KnowledgeItem>, usize), ForgeError> {
        let terms = query_terms(opts.query);
        let mut seen = HashSet::new();
        let items: Vec<KnowledgeItem> = self
            .storage
            .list_enabled_knowledge(project_id, 500)?
            .into_iter()
            .filter(|item| seen.insert(normalize_rule(&item.title)))
            .collect();
        let total = items.len();
        if max_items == 0 {
            return Ok((Vec::new(), total));
        }
        if terms.is_empty() {
            return Ok((items.into_iter().take(max_items).collect(), total));
        }
        let mut relevant: Vec<(f32, KnowledgeItem)> = items
            .into_iter()
            .filter_map(|item| {
                let rel = relevance_score(&terms, &format!("{} {}", item.title, item.content));
                (rel > 0.0).then_some((rel, item))
            })
            .collect();
        if relevant.is_empty() {
            // No lexical match: keep the previous behavior of injecting the
            // most recently updated items instead of nothing.
            let fallback: Vec<KnowledgeItem> = self
                .storage
                .list_enabled_knowledge(project_id, max_items)?
                .into_iter()
                .take(max_items)
                .collect();
            return Ok((fallback, total));
        }
        relevant.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.1.updated_at.cmp(&a.1.updated_at))
        });
        Ok((relevant.into_iter().take(max_items).map(|(_, item)| item).collect(), total))
    }

    fn select_experiences(
        &self,
        project_id: Option<&str>,
        max_items: usize,
        opts: &MemoryBriefOptions,
        covered_by_playbook: &HashSet<String>,
    ) -> Result<(Vec<Experience>, usize), ForgeError> {
        let terms = query_terms(opts.query);
        let mut scored: Vec<(f32, f32, u32, Experience)> = Vec::new();
        for exp in self.storage.list_experiences(None, 500)? {
            if !experience_is_injected(&exp) || covered_by_playbook.contains(&exp.id) {
                continue;
            }
            if !crate::experience_in_scope(&exp.scope_json, project_id) {
                continue;
            }
            if !facets_match(&exp.facets_json, opts) {
                continue;
            }
            let rel = relevance_score(&terms, &format!("{} {}", exp.title, exp.rule));
            let pin_bonus = if exp.policy == "pinned" { 1.0 } else { 0.0 };
            let score = exp.confidence + pin_bonus + rel * 0.6 + (exp.occurrences.min(10) as f32) * 0.01;
            scored.push((score, exp.confidence, exp.occurrences, exp));
        }
        scored.sort_by(|a, b| {
            b.0.partial_cmp(&a.0)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
                .then_with(|| b.2.cmp(&a.2))
        });
        let mut seen = HashSet::new();
        let mut unique: Vec<Experience> = Vec::new();
        for (_, _, _, exp) in scored {
            if seen.insert(normalize_rule(&exp.rule)) {
                unique.push(exp);
            }
        }
        let total = unique.len();
        unique.truncate(max_items);
        Ok((unique, total))
    }

    /// Knowledge + playbook + experiences fragment ranked by the task query,
    /// including `[memory #id]` prefixes and an index hint when items were not
    /// inlined. Returns the injected experience/knowledge ids as well.
    pub fn context_brief(
        &self,
        project_id: Option<&str>,
        max_items: usize,
        opts: &MemoryBriefOptions,
    ) -> Result<(String, Vec<String>, Vec<String>), ForgeError> {
        let playbook = match project_id {
            Some(pid) => self.active_playbook(pid)?,
            None => None,
        };
        // Experiences already compiled into the active playbook are not repeated
        // as raw entries; newer experiences outside source_ids still inline.
        let covered_by_playbook: HashSet<String> = playbook
            .as_ref()
            .and_then(|rev| serde_json::from_str::<Vec<String>>(&rev.source_ids_json).ok())
            .unwrap_or_default()
            .into_iter()
            .collect();
        let (knowledge, knowledge_total) = self.select_knowledge(project_id, max_items, opts)?;
        let (experiences, experience_total) =
            self.select_experiences(project_id, max_items, opts, &covered_by_playbook)?;
        if knowledge.is_empty() && experiences.is_empty() && playbook.is_none() {
            return Ok((String::new(), Vec::new(), Vec::new()));
        }
        let mut out = String::new();
        if let Some(playbook) = &playbook {
            out.push_str(&format!(
                "\n\nProject memory playbook (compiled guidance, revision {}):\n{}\n",
                playbook.revision, playbook.content
            ));
        }
        if !knowledge.is_empty() {
            out.push_str("\n\nProject knowledge (verified by the team):\n");
            for item in &knowledge {
                out.push_str(&format!(
                    "- [memory #{}] [{}] {}: {}\n",
                    short_id(&item.id),
                    item.kind,
                    item.title,
                    item.content
                ));
            }
        }
        if !experiences.is_empty() {
            out.push_str("\nActive engineering experiences:\n");
            for exp in &experiences {
                let pinned = if exp.policy == "pinned" { "pinned, " } else { "" };
                out.push_str(&format!(
                    "- [memory #{}] {} ({pinned}confidence {:.2}, {} uses)\n",
                    short_id(&exp.id),
                    exp.rule,
                    exp.confidence,
                    exp.occurrences
                ));
            }
        }
        let hidden = knowledge_total.saturating_sub(knowledge.len())
            + experience_total.saturating_sub(experiences.len());
        if hidden > 0 {
            out.push_str(&format!(
                "\n({hidden} more memory entries are not inlined; call memory_search(query) to find them, or memory_get(id) with a #id.)\n"
            ));
        }
        let experience_ids = experiences.into_iter().map(|e| e.id).collect();
        let knowledge_ids = knowledge.into_iter().map(|k| k.id).collect();
        Ok((out, experience_ids, knowledge_ids))
    }

    /// Search non-muted experiences and enabled knowledge for this project.
    pub fn search_memory(
        &self,
        project_id: Option<&str>,
        query: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<Vec<MemoryHit>, ForgeError> {
        let terms = query_terms(query);
        let limit = limit.clamp(1, 20);
        let include_knowledge = kind.map(|k| k == "knowledge" || k == "all").unwrap_or(true);
        let include_experience = kind.map(|k| k == "experience" || k == "all").unwrap_or(true);
        let mut hits: Vec<MemoryHit> = Vec::new();
        if include_knowledge {
            for item in self.storage.list_enabled_knowledge(project_id, 500)? {
                let rel = relevance_score(&terms, &format!("{} {}", item.title, item.content));
                if !terms.is_empty() && rel <= 0.0 {
                    continue;
                }
                hits.push(MemoryHit {
                    id: item.id,
                    kind: "knowledge".into(),
                    subtype: item.kind,
                    title: item.title,
                    content: item.content,
                    confidence: None,
                    occurrences: None,
                    applied_count: item.applied_count,
                    status: Some(if item.enabled { "enabled" } else { "disabled" }.into()),
                    policy: None,
                    score: rel * 2.0 + item.applied_count as f32 * 0.01,
                });
            }
        }
        if include_experience {
            for exp in self.storage.list_experiences(None, 500)? {
                if exp.policy == "muted" || !crate::experience_in_scope(&exp.scope_json, project_id) {
                    continue;
                }
                let rel = relevance_score(&terms, &format!("{} {}", exp.title, exp.rule));
                if !terms.is_empty() && rel <= 0.0 {
                    continue;
                }
                let pin_bonus = if exp.policy == "pinned" { 0.5 } else { 0.0 };
                hits.push(MemoryHit {
                    id: exp.id,
                    kind: "experience".into(),
                    subtype: "experience".into(),
                    title: exp.title,
                    content: exp.rule,
                    confidence: Some(exp.confidence),
                    occurrences: Some(exp.occurrences),
                    applied_count: exp.occurrences,
                    status: Some(exp.status.as_str().into()),
                    policy: Some(exp.policy),
                    score: rel * 2.0 + exp.confidence + pin_bonus,
                });
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.id.cmp(&b.id))
        });
        hits.truncate(limit);
        Ok(hits)
    }

    /// Resolve a memory entry by full id or unique prefix (at least 4 chars).
    pub fn get_memory(&self, project_id: Option<&str>, id_prefix: &str) -> Result<Option<MemoryHit>, ForgeError> {
        let prefix = id_prefix.trim().trim_start_matches('#');
        if prefix.len() < 4 {
            return Err(ForgeError::InvalidInput(
                "memory id prefix must be at least 4 characters".into(),
            ));
        }
        let mut matches: Vec<MemoryHit> = Vec::new();
        for item in self.storage.list_knowledge(None, 2000)? {
            if !item.id.starts_with(prefix) {
                continue;
            }
            if let Some(pid) = project_id {
                if item.project_id.as_deref().is_some_and(|item_pid| item_pid != pid) {
                    continue;
                }
            }
            matches.push(MemoryHit {
                id: item.id,
                kind: "knowledge".into(),
                subtype: item.kind,
                title: item.title,
                content: item.content,
                confidence: None,
                occurrences: None,
                applied_count: item.applied_count,
                status: Some(if item.enabled { "enabled" } else { "disabled" }.into()),
                policy: None,
                score: 0.0,
            });
        }
        for exp in self.storage.list_experiences(None, 2000)? {
            if !exp.id.starts_with(prefix) || exp.policy == "muted" {
                continue;
            }
            if !crate::experience_in_scope(&exp.scope_json, project_id) {
                continue;
            }
            matches.push(MemoryHit {
                id: exp.id,
                kind: "experience".into(),
                subtype: "experience".into(),
                title: exp.title,
                content: exp.rule,
                confidence: Some(exp.confidence),
                occurrences: Some(exp.occurrences),
                applied_count: exp.occurrences,
                status: Some(exp.status.as_str().into()),
                policy: Some(exp.policy),
                score: 0.0,
            });
        }
        match matches.len() {
            0 => Ok(None),
            1 => Ok(matches.into_iter().next()),
            _ => Err(ForgeError::InvalidInput(format!(
                "memory id prefix '{prefix}' is ambiguous ({} matches)",
                matches.len()
            ))),
        }
    }

    /// Append a `memory.cited` event for entries returned by `memory_get` /
    /// referenced from `memory_search`, so the Memory page can show what the
    /// agent actually looked up (separate from prompt injection counts).
    pub fn record_citations(
        &self,
        run_id: &str,
        project_id: Option<&str>,
        knowledge_ids: &[String],
        experience_ids: &[String],
    ) -> Result<(), ForgeError> {
        if knowledge_ids.is_empty() && experience_ids.is_empty() {
            return Ok(());
        }
        self.storage.append_event(forge_store::NewEvent {
            project_id: project_id.map(str::to_string),
            run_id: Some(run_id.to_string()),
            task_id: None,
            attempt_id: None,
            event_type: "memory.cited".into(),
            payload_json: json!({
                "knowledgeIds": knowledge_ids,
                "experienceIds": experience_ids,
            })
            .to_string(),
        })?;
        Ok(())
    }
}
