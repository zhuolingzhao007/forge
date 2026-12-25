use super::*;
use rusqlite::{params, OptionalExtension};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContextSourceRecord {
    pub id: String,
    pub scope: String,
    pub label: String,
    pub kind: String,
    pub bytes: i64,
    pub chunks: i64,
    pub returned_bytes: i64,
    pub created_at: i64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ContextChunkRecord {
    pub id: i64,
    pub source_id: String,
    pub label: String,
    pub scope: String,
    pub chunk_index: i64,
    pub start_line: i64,
    pub content: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ContextStats {
    pub source_count: i64,
    pub chunk_count: i64,
    pub indexed_bytes: i64,
    pub returned_bytes: i64,
}

impl Storage {
    /// Stores an indexed context source and its chunks in one transaction.
    pub fn insert_context_source(
        &self,
        scope: &str,
        label: &str,
        kind: &str,
        bytes: usize,
        returned_bytes: usize,
        chunks: &[(usize, String)],
    ) -> Result<ContextSourceRecord, StorageError> {
        let now = now_millis();
        let source = ContextSourceRecord {
            id: uuid::Uuid::new_v4().to_string(),
            scope: scope.to_string(),
            label: label.to_string(),
            kind: kind.to_string(),
            bytes: bytes as i64,
            chunks: chunks.len() as i64,
            returned_bytes: returned_bytes as i64,
            created_at: now,
        };
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO context_sources(id, scope, label, kind, bytes, chunks, returned_bytes, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                source.id,
                source.scope,
                source.label,
                source.kind,
                source.bytes,
                source.chunks,
                source.returned_bytes,
                source.created_at
            ],
        )?;
        for (index, (start_line, content)) in chunks.iter().enumerate() {
            tx.execute(
                "INSERT INTO context_chunks(source_id, scope, chunk_index, start_line, content, created_at) VALUES (?1,?2,?3,?4,?5,?6)",
                params![source.id, source.scope, index as i64, *start_line as i64, content, now],
            )?;
        }
        tx.commit()?;
        Ok(source)
    }

    pub fn set_context_returned_bytes(
        &self,
        scope: &str,
        source_id: &str,
        returned_bytes: usize,
    ) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "UPDATE context_sources SET returned_bytes=?3 WHERE scope=?1 AND id=?2",
            params![scope, source_id, returned_bytes as i64],
        )?;
        Ok(())
    }

    /// Chunk-level substring search (all terms must match within one chunk).
    /// Uses instr(lower(...)) so punctuation, `%`/`_` and CJK substrings work without escaping.
    pub fn search_context_chunks(
        &self,
        scope: &str,
        terms: &[String],
        label: Option<&str>,
        source_ids: Option<&[String]>,
        limit: usize,
    ) -> Result<Vec<ContextChunkRecord>, StorageError> {
        if scope.is_empty() || terms.is_empty() {
            return Ok(Vec::new());
        }
        if let Some(ids) = source_ids {
            if ids.is_empty() {
                return Ok(Vec::new());
            }
        }
        let conn = self.conn.lock().unwrap();
        let mut sql = String::from(
            "SELECT c.id, c.source_id, s.label, c.scope, c.chunk_index, c.start_line, c.content \
             FROM context_chunks c JOIN context_sources s ON s.id = c.source_id WHERE c.scope = ?1",
        );
        let mut bound: Vec<String> = vec![scope.to_string()];
        for term in terms {
            if term.trim().is_empty() {
                continue;
            }
            let placeholder = bound.len() + 1;
            sql.push_str(&format!(" AND instr(lower(c.content), lower(?{placeholder})) > 0"));
            bound.push(term.trim().to_string());
        }
        if bound.len() == 1 {
            return Ok(Vec::new());
        }
        if let Some(label) = label.map(str::trim).filter(|s| !s.is_empty()) {
            let p1 = bound.len() + 1;
            let p2 = bound.len() + 2;
            sql.push_str(&format!(" AND (s.id = ?{p1} OR instr(lower(s.label), lower(?{p2})) > 0)"));
            bound.push(label.to_string());
            bound.push(label.to_string());
        }
        if let Some(ids) = source_ids {
            let placeholders: Vec<String> = ids
                .iter()
                .enumerate()
                .map(|(i, _)| format!("?{}", bound.len() + 1 + i))
                .collect();
            sql.push_str(&format!(" AND c.source_id IN ({})", placeholders.join(",")));
            bound.extend(ids.iter().cloned());
        }
        sql.push_str(&format!(
            " ORDER BY s.created_at DESC, c.chunk_index ASC LIMIT {}",
            limit.clamp(1, 1000)
        ));
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
            Ok(ContextChunkRecord {
                id: row.get(0)?,
                source_id: row.get(1)?,
                label: row.get(2)?,
                scope: row.get(3)?,
                chunk_index: row.get(4)?,
                start_line: row.get(5)?,
                content: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn list_context_sources(&self, scope: &str, limit: usize) -> Result<Vec<ContextSourceRecord>, StorageError> {
        if scope.is_empty() {
            return Ok(Vec::new());
        }
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, scope, label, kind, bytes, chunks, returned_bytes, created_at \
             FROM context_sources WHERE scope=?1 ORDER BY created_at DESC, rowid DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![scope, limit as i64], |row| {
            Ok(ContextSourceRecord {
                id: row.get(0)?,
                scope: row.get(1)?,
                label: row.get(2)?,
                kind: row.get(3)?,
                bytes: row.get(4)?,
                chunks: row.get(5)?,
                returned_bytes: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn context_stats(&self, scope: &str) -> Result<ContextStats, StorageError> {
        if scope.is_empty() {
            return Ok(ContextStats::default());
        }
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(chunks), 0), COALESCE(SUM(bytes), 0), COALESCE(SUM(returned_bytes), 0) \
             FROM context_sources WHERE scope=?1",
            params![scope],
            |row| {
                Ok(ContextStats {
                    source_count: row.get(0)?,
                    chunk_count: row.get(1)?,
                    indexed_bytes: row.get(2)?,
                    returned_bytes: row.get(3)?,
                })
            },
        )
        .map_err(Into::into)
    }

    /// Deletes indexed sources in one workspace scope (all, or by source id/label).
    pub fn purge_context_sources(
        &self,
        scope: &str,
        source: Option<&str>,
        all: bool,
    ) -> Result<(usize, usize), StorageError> {
        if scope.is_empty() || (!all && source.map(str::trim).unwrap_or("").is_empty()) {
            return Ok((0, 0));
        }
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let source_ids: Vec<String> = if all {
            let mut stmt = tx.prepare("SELECT id FROM context_sources WHERE scope=?1")?;
            let rows = stmt.query_map(params![scope], |row| row.get::<_, String>(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            let target = source.unwrap_or_default().trim();
            let by_id: Option<String> = tx
                .query_row(
                    "SELECT id FROM context_sources WHERE scope=?1 AND id=?2",
                    params![scope, target],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(id) = by_id {
                vec![id]
            } else {
                // Label purges target only the newest matching source to keep deletion unambiguous.
                let mut stmt = tx.prepare(
                    "SELECT id FROM context_sources WHERE scope=?1 AND lower(label)=lower(?2) ORDER BY created_at DESC, rowid DESC LIMIT 1",
                )?;
                let rows = stmt.query_map(params![scope, target], |row| row.get::<_, String>(0))?;
                rows.collect::<Result<Vec<_>, _>>()?
            }
        };
        let mut chunks_deleted = 0;
        let mut sources_deleted = 0;
        for id in &source_ids {
            chunks_deleted += tx.execute("DELETE FROM context_chunks WHERE source_id=?1", params![id])?;
            sources_deleted += tx.execute("DELETE FROM context_sources WHERE id=?1", params![id])?;
        }
        tx.commit()?;
        Ok((sources_deleted, chunks_deleted))
    }

    /// Reclaims transient `context_sources`/`context_chunks` older than `older_than_ms`
    /// so ephemeral shell/command outputs do not bloat SQLite indefinitely.
    pub fn purge_expired_context_sources(
        &self,
        older_than_ms: i64,
    ) -> Result<(usize, usize), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        let chunks = tx.execute(
            "DELETE FROM context_chunks WHERE source_id IN (SELECT id FROM context_sources WHERE created_at < ?1)",
            params![older_than_ms],
        )?;
        let sources = tx.execute(
            "DELETE FROM context_sources WHERE created_at < ?1",
            params![older_than_ms],
        )?;
        tx.commit()?;
        Ok((sources, chunks))
    }
}

#[cfg(test)]
#[path = "context_mode_tests.rs"]
mod tests;
