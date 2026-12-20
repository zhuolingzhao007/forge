use super::*;
use rusqlite::{params, OptionalExtension};

impl Storage {
    pub fn list_indexed_files(&self, project_id: &str) -> Result<Vec<IndexedFileRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT project_id, relative_path, content_hash, size_bytes, language, component_id, indexed_at FROM indexed_files WHERE project_id=?1")?;
        let mapped = stmt.query_map(params![project_id], |row| Ok(IndexedFileRecord {
            project_id: row.get(0)?, relative_path: row.get(1)?, content_hash: row.get(2)?, size_bytes: row.get(3)?,
            language: row.get(4)?, component_id: row.get(5)?, indexed_at: row.get(6)?,
        }))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn upsert_indexed_file(&self, f: &IndexedFileRecord) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO indexed_files(project_id, relative_path, content_hash, size_bytes, language, component_id, indexed_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7)\n             ON CONFLICT(project_id, relative_path) DO UPDATE SET content_hash=excluded.content_hash, size_bytes=excluded.size_bytes, language=excluded.language, component_id=excluded.component_id, indexed_at=excluded.indexed_at",
            params![f.project_id, f.relative_path, f.content_hash, f.size_bytes, f.language, f.component_id, f.indexed_at],
        )?;
        Ok(())
    }

    pub fn remove_indexed_file(&self, project_id: &str, relative_path: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM indexed_files WHERE project_id=?1 AND relative_path=?2", params![project_id, relative_path])?;
        conn.execute("DELETE FROM project_symbols WHERE project_id=?1 AND path=?2", params![project_id, relative_path])?;
        Ok(())
    }

    pub fn replace_components(&self, project_id: &str, components: &[ComponentRecord]) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM project_components WHERE project_id=?1", params![project_id])?;
        for c in components {
            conn.execute(
                "INSERT INTO project_components(project_id, id, name, root, language, manifest) VALUES (?1,?2,?3,?4,?5,?6)",
                params![project_id, c.id, c.name, c.root, c.language, c.manifest],
            )?;
        }
        Ok(())
    }

    pub fn list_components(&self, project_id: &str) -> Result<Vec<ComponentRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT project_id, id, name, root, language, manifest FROM project_components WHERE project_id=?1 ORDER BY id")?;
        let mapped = stmt.query_map(params![project_id], |row| Ok(ComponentRecord {
            project_id: row.get(0)?, id: row.get(1)?, name: row.get(2)?, root: row.get(3)?, language: row.get(4)?, manifest: row.get(5)?,
        }))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn replace_symbols_for_path(&self, project_id: &str, path: &str, symbols: &[SymbolRecord]) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute("DELETE FROM project_symbols WHERE project_id=?1 AND path=?2", params![project_id, path])?;
        for sym in symbols {
            conn.execute(
                "INSERT OR IGNORE INTO project_symbols(project_id, path, line, name, kind, container) VALUES (?1,?2,?3,?4,?5,?6)",
                params![project_id, sym.path, sym.line, sym.name, sym.kind, sym.container],
            )?;
        }
        Ok(())
    }

    pub fn search_symbols(&self, project_id: &str, query: &str, limit: usize) -> Result<Vec<SymbolRecord>, StorageError> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT project_id, path, line, name, kind, container FROM project_symbols\n             WHERE project_id=?1 AND (name LIKE ?2 OR kind LIKE ?2) ORDER BY name LIMIT ?3",
        )?;
        let pattern = format!("%{query}%");
        let mapped = stmt.query_map(params![project_id, pattern, limit as i64], |row| Ok(SymbolRecord {
            project_id: row.get(0)?, path: row.get(1)?, line: row.get(2)?, name: row.get(3)?, kind: row.get(4)?, container: row.get(5)?,
        }))?;
        Ok(mapped.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn set_index_meta(&self, project_id: &str, root: &str, generation: i64, fingerprint: &str) -> Result<(), StorageError> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO project_index_meta(project_id, root, generation, fingerprint, updated_at) VALUES (?1,?2,?3,?4,?5)\n             ON CONFLICT(project_id) DO UPDATE SET generation=excluded.generation, fingerprint=excluded.fingerprint, updated_at=excluded.updated_at",
            params![project_id, root, generation, fingerprint, now_millis()],
        )?;
        Ok(())
    }

    pub fn index_generation(&self, project_id: &str) -> Result<i64, StorageError> {
        let conn = self.conn.lock().unwrap();
        let gen: Option<i64> = conn.query_row("SELECT generation FROM project_index_meta WHERE project_id=?1", params![project_id], |r| r.get(0)).optional()?;
        Ok(gen.unwrap_or(0))
    }
}
