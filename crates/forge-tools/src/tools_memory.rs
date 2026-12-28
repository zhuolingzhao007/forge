use super::*;
use forge_knowledge::{KnowledgeService, MemoryHit};

fn short_id(id: &str) -> String {
    id.chars().take(8).collect()
}

impl ToolGateway {
    fn memory_project_id(&self) -> Option<String> {
        let storage = self.storage.as_ref()?;
        let root = self.root.canonicalize().unwrap_or_else(|_| self.root.clone());
        storage
            .find_project_by_root(&root.to_string_lossy())
            .ok()
            .flatten()
            .map(|project| project.id.as_str().to_string())
    }

    fn memory_service(&self) -> Result<(KnowledgeService, Option<String>), ToolFailure> {
        let Some(storage) = &self.storage else {
            return Err(ToolFailure::new(
                "MEMORY_UNAVAILABLE",
                "memory tools require a storage-backed gateway",
            ));
        };
        let project = self.memory_project_id().ok_or_else(|| ToolFailure::new(
            "MEMORY_UNAVAILABLE", "memory tools require a registered project directory",
        ))?;
        Ok((KnowledgeService::new(storage.clone()), Some(project)))
    }

    pub(crate) fn memory_search(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        #[derive(Deserialize)]
        struct MemorySearchArgs {
            query: String,
            #[serde(default)]
            kind: Option<String>,
            #[serde(default)]
            limit: Option<u32>,
        }
        let args: MemorySearchArgs = serde_json::from_value(args)
            .map_err(|e| ToolFailure::new("INVALID_ARGS", format!("memory_search: {e}")))?;
        let query = args.query.trim();
        if query.is_empty() {
            return Err(ToolFailure::new("INVALID_ARGS", "memory_search requires a non-empty query"));
        }
        let (service, project_id) = self.memory_service()?;
        let limit = args.limit.unwrap_or(8).clamp(1, 20) as usize;
        let hits = service
            .search_memory(project_id.as_deref(), query, args.kind.as_deref(), limit)
            .map_err(|e| ToolFailure::new("MEMORY_ERROR", e.to_string()))?;
        if let Some(run_id) = &self.run_id {
            let knowledge_ids: Vec<String> = hits
                .iter()
                .filter(|hit| hit.kind == "knowledge")
                .map(|hit| hit.id.clone())
                .collect();
            let experience_ids: Vec<String> = hits
                .iter()
                .filter(|hit| hit.kind == "experience")
                .map(|hit| hit.id.clone())
                .collect();
            let _ = service.record_citations(
                run_id.as_str(),
                project_id.as_deref(),
                &knowledge_ids,
                &experience_ids,
            );
        }
        let mut body = String::new();
        for hit in &hits {
            let tag = if hit.kind == "knowledge" {
                format!("knowledge/{}", hit.subtype)
            } else {
                "experience".to_string()
            };
            body.push_str(&format!(
                "- [memory #{}] ({tag}) {}: {}\n",
                short_id(&hit.id),
                hit.title,
                hit.content
            ));
        }
        if body.is_empty() {
            body.push_str("No memory entries matched the query.\n");
        }
        Ok(ToolExecuteResult::text(
            body,
            json!({"count": hits.len(), "hits": hits}),
        ))
    }

    pub(crate) fn memory_get(&self, args: Value) -> Result<ToolExecuteResult, ToolFailure> {
        let id = args
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| ToolFailure::new("INVALID_ARGS", "memory_get requires `id`"))?;
        let (service, project_id) = self.memory_service()?;
        let hit: MemoryHit = service
            .get_memory(project_id.as_deref(), id)
            .map_err(|e| ToolFailure::new("MEMORY_ERROR", e.to_string()))?
            .ok_or_else(|| ToolFailure::new("NOT_FOUND", format!("memory entry not found: {id}")))?;
        if let Some(run_id) = &self.run_id {
            let knowledge_ids = if hit.kind == "knowledge" { vec![hit.id.clone()] } else { Vec::new() };
            let experience_ids = if hit.kind == "experience" { vec![hit.id.clone()] } else { Vec::new() };
            let _ = service.record_citations(
                run_id.as_str(),
                project_id.as_deref(),
                &knowledge_ids,
                &experience_ids,
            );
        }
        let mut body = format!(
            "#{} [{} / {}] {}\n{}\n",
            short_id(&hit.id),
            hit.kind,
            hit.subtype,
            hit.title,
            hit.content
        );
        if let Some(confidence) = hit.confidence {
            body.push_str(&format!(
                "(confidence {:.2}, {} uses, policy {})\n",
                confidence,
                hit.occurrences.unwrap_or(0),
                hit.policy.as_deref().unwrap_or("auto")
            ));
        } else {
            body.push_str(&format!("(injected {} times)\n", hit.applied_count));
        }
        Ok(ToolExecuteResult::text(body, json!({"item": hit})))
    }
}
