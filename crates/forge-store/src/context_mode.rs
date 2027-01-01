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

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct ContextIndexHealth {
    pub source_count: i64,
    pub chunk_count: i64,
    pub indexed_bytes: i64,
    pub returned_bytes: i64,
    pub word_index_rows: i64,
    pub trigram_index_rows: i64,
    pub word_index_ok: bool,
    pub trigram_index_ok: bool,
}

/// Builds an FTS5 MATCH expression: each term is a quoted phrase, joined by AND.
fn fts_match_query(terms: &[String]) -> String {
    let mut parts: Vec<String> = Vec::new();
    for term in terms {
        let trimmed = term.trim();
        if trimmed.is_empty() {
            continue;
        }
        parts.push(format!("\"{}\"", trimmed.replace('"', "\"\"")));
    }
    parts.join(" AND ")
}

/// Ranks chunks in one FTS5 index by BM25 and returns chunk ids in rank order.
fn fts_ranked_chunk_ids(
    conn: &rusqlite::Connection,
    table: &str,
    match_query: &str,
    scope: &str,
    label: Option<&str>,
    source_ids: Option<&[String]>,
    limit: usize,
) -> Result<Vec<i64>, rusqlite::Error> {
    let mut sql = format!(
        "SELECT c.id FROM {table} JOIN context_chunks c ON c.id = {table}.rowid \
         JOIN context_sources s ON s.id = c.source_id \
         WHERE {table} MATCH ?1 AND c.scope = ?2"
    );
    let mut bound: Vec<String> = vec![match_query.to_string(), scope.to_string()];
    if let Some(label) = label.map(str::trim).filter(|s| !s.is_empty()) {
        let p1 = bound.len() + 1;
        let p2 = bound.len() + 2;
        sql.push_str(&format!(
            " AND (s.id = ?{p1} OR instr(lower(s.label), lower(?{p2})) > 0)"
        ));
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
        " ORDER BY bm25({table}) ASC, c.id ASC LIMIT {}",
        limit.clamp(1, 1000)
    ));
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
        row.get::<_, i64>(0)
    })?;
    rows.collect()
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

    /// Chunk-level search (all terms must match within one chunk).
    /// Ranks matches with SQLite FTS5 (porter + trigram indexes fused by Reciprocal Rank Fusion),
    /// falling back to substring search for short/CJK/punctuation queries the tokenizer cannot cover.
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
        if let Ok(ranked) =
            Self::search_context_chunks_ranked(&conn, terms, scope, label, source_ids, limit)
        {
            if !ranked.is_empty() {
                return Ok(ranked);
            }
        }
        // Substring fallback: keeps punctuation, `%`/`_` and short CJK substrings searchable.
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
            sql.push_str(&format!(
                " AND instr(lower(c.content), lower(?{placeholder})) > 0"
            ));
            bound.push(term.trim().to_string());
        }
        if bound.len() == 1 {
            return Ok(Vec::new());
        }
        if let Some(label) = label.map(str::trim).filter(|s| !s.is_empty()) {
            let p1 = bound.len() + 1;
            let p2 = bound.len() + 2;
            sql.push_str(&format!(
                " AND (s.id = ?{p1} OR instr(lower(s.label), lower(?{p2})) > 0)"
            ));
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

    fn search_context_chunks_ranked(
        conn: &rusqlite::Connection,
        terms: &[String],
        scope: &str,
        label: Option<&str>,
        source_ids: Option<&[String]>,
        limit: usize,
    ) -> Result<Vec<ContextChunkRecord>, rusqlite::Error> {
        let query = fts_match_query(terms);
        if query.is_empty() {
            return Ok(Vec::new());
        }
        let limit = limit.clamp(1, 1000);
        let candidate_limit = limit.saturating_mul(4).max(32).min(1000);
        let porter = fts_ranked_chunk_ids(
            conn,
            "context_chunks_fts",
            &query,
            scope,
            label,
            source_ids,
            candidate_limit,
        )?;
        let trigram = if terms.iter().all(|term| term.trim().chars().count() >= 3) {
            fts_ranked_chunk_ids(
                conn,
                "context_chunks_trigram",
                &query,
                scope,
                label,
                source_ids,
                candidate_limit,
            )?
        } else {
            Vec::new()
        };
        if porter.is_empty() && trigram.is_empty() {
            return Ok(Vec::new());
        }
        // Reciprocal Rank Fusion over the porter and trigram BM25 rankings (k = 60).
        const RRF_K: f64 = 60.0;
        let mut scores: std::collections::HashMap<i64, f64> = std::collections::HashMap::new();
        for (rank, id) in porter.iter().enumerate() {
            *scores.entry(*id).or_insert(0.0) += 1.0 / (RRF_K + (rank + 1) as f64);
        }
        for (rank, id) in trigram.iter().enumerate() {
            *scores.entry(*id).or_insert(0.0) += 1.0 / (RRF_K + (rank + 1) as f64);
        }
        let mut ids: Vec<i64> = scores.keys().copied().collect();
        ids.sort_by(|a, b| {
            scores[b]
                .partial_cmp(&scores[a])
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.cmp(b))
        });
        ids.truncate(limit);
        let placeholders: Vec<String> = (0..ids.len()).map(|i| format!("?{}", i + 1)).collect();
        let sql = format!(
            "SELECT c.id, c.source_id, s.label, c.scope, c.chunk_index, c.start_line, c.content \
             FROM context_chunks c JOIN context_sources s ON s.id = c.source_id \
             WHERE c.id IN ({})",
            placeholders.join(",")
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(ids.iter()), |row| {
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
        let mut records: Vec<ContextChunkRecord> = rows.collect::<Result<Vec<_>, _>>()?;
        let order: std::collections::HashMap<i64, usize> =
            ids.iter().enumerate().map(|(i, id)| (*id, i)).collect();
        records.sort_by_key(|record| order.get(&record.id).copied().unwrap_or(usize::MAX));
        Ok(records)
    }

    pub fn list_context_sources(
        &self,
        scope: &str,
        limit: usize,
    ) -> Result<Vec<ContextSourceRecord>, StorageError> {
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

    /// Reports index stats and verifies both FTS5 indexes against context_chunks.
    pub fn context_index_health(&self, scope: &str) -> Result<ContextIndexHealth, StorageError> {
        let stats = self.context_stats(scope)?;
        let conn = self.conn.lock().unwrap();
        let total_chunks: i64 =
            conn.query_row("SELECT count(*) FROM context_chunks", [], |row| row.get(0))?;
        let word_index_rows: i64 =
            conn.query_row("SELECT count(*) FROM context_chunks_fts", [], |row| {
                row.get(0)
            })?;
        let trigram_index_rows: i64 =
            conn.query_row("SELECT count(*) FROM context_chunks_trigram", [], |row| {
                row.get(0)
            })?;
        Ok(ContextIndexHealth {
            source_count: stats.source_count,
            chunk_count: stats.chunk_count,
            indexed_bytes: stats.indexed_bytes,
            returned_bytes: stats.returned_bytes,
            word_index_rows,
            trigram_index_rows,
            word_index_ok: word_index_rows == total_chunks,
            trigram_index_ok: trigram_index_rows == total_chunks,
        })
    }

    /// Loads one indexed source (by id first, then newest matching label) with all its chunks.
    pub fn get_context_source(
        &self,
        scope: &str,
        source: &str,
    ) -> Result<Option<(ContextSourceRecord, Vec<ContextChunkRecord>)>, StorageError> {
        let key = source.trim();
        if scope.is_empty() || key.is_empty() {
            return Ok(None);
        }
        let conn = self.conn.lock().unwrap();
        let by_id = conn
            .query_row(
                "SELECT id, scope, label, kind, bytes, chunks, returned_bytes, created_at \
                 FROM context_sources WHERE scope=?1 AND id=?2",
                params![scope, key],
                |row| {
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
                },
            )
            .optional()?;
        let record = match by_id {
            Some(record) => Some(record),
            None => conn
                .query_row(
                    "SELECT id, scope, label, kind, bytes, chunks, returned_bytes, created_at \
                     FROM context_sources WHERE scope=?1 AND label=?2 \
                     ORDER BY created_at DESC, rowid DESC LIMIT 1",
                    params![scope, key],
                    |row| {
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
                    },
                )
                .optional()?,
        };
        let Some(record) = record else {
            return Ok(None);
        };
        let mut stmt = conn.prepare(
            "SELECT c.id, c.source_id, s.label, c.scope, c.chunk_index, c.start_line, c.content \
             FROM context_chunks c JOIN context_sources s ON s.id = c.source_id \
             WHERE c.source_id=?1 ORDER BY c.chunk_index ASC, c.id ASC",
        )?;
        let rows = stmt.query_map([&record.id], |row| {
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
        let chunks = rows.collect::<Result<Vec<_>, _>>()?;
        Ok(Some((record, chunks)))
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
            chunks_deleted +=
                tx.execute("DELETE FROM context_chunks WHERE source_id=?1", params![id])?;
            sources_deleted +=
                tx.execute("DELETE FROM context_sources WHERE id=?1", params![id])?;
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
