use super::*;
use rusqlite::{params, OptionalExtension};

impl Storage {
    // Offline index callers can supply an unregistered id. Once either the id
    // or root has been registered, both must refer to the same live checkout.
    fn verify_index_root(&self, id: &str, root: &str) -> Result<(), StorageError> {
        let registered: bool = self.conn.lock().unwrap().query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE id=?1 OR root=?2)",
            params![id, root],
            |r| r.get(0),
        )?;
        if registered && self.project_for_workspace(id)?.root != root {
            return Err(StorageError::InvalidValue("index project root mismatch".into()));
        }
        Ok(())
    }

    pub fn index_checkpoint(&self, id: &str, root: &str) -> Result<(i64, bool), StorageError> {
        self.verify_index_root(id, root)?;
        let conn = self.conn.lock().unwrap();
        Ok(conn.query_row(
            "SELECT generation, atomically_published AND root=?2 FROM project_index_meta WHERE project_id=?1",
            params![id, root], |row| Ok((row.get(0)?, row.get(1)?)),
        ).optional()?.unwrap_or_default())
    }

    pub fn publish_index(&self, update: &IndexUpdate) -> Result<(), StorageError> {
        let id = update.project_id.as_str();
        self.verify_index_root(id, &update.root)?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        if Self::generation(&tx, id)? != update.base_generation {
            return Err(StorageError::InvalidValue(
                "index changed during scan, retry".into(),
            ));
        }
        let wrong_root: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE (id=?1 AND root<>?2) OR (id<>?1 AND root=?2))",
            params![id, update.root],
            |r| r.get(0),
        )?;
        if wrong_root {
            return Err(StorageError::InvalidValue(
                "project root changed during scan".into(),
            ));
        }
        Self::write_components(&tx, id, &update.components)?;
        for (file, symbols) in &update.changed {
            if file.project_id != id {
                return Err(StorageError::InvalidValue(
                    "indexed file belongs to another project".into(),
                ));
            }
            Self::write_file(&tx, file)?;
            Self::write_symbols(&tx, id, &file.relative_path, symbols)?;
        }
        for path in &update.removed {
            Self::delete_file(&tx, id, path)?;
        }
        Self::write_meta(
            &tx,
            id,
            &update.root,
            update.base_generation + 1,
            &update.fingerprint,
            true,
        )?;
        tx.commit()?;
        Ok(())
    }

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
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::write_file(&tx, f)?;
        Self::advance_index(&tx, &f.project_id, false)?;
        tx.commit()?;
        Ok(())
    }

    // An invalidation removes the file and its symbols together. Legacy
    // single-table writes require a full scan before trusting hashes again.
    fn advance_index(conn: &Connection, project_id: &str, atomic: bool) -> Result<(), StorageError> {
        conn.execute(
            "INSERT INTO project_index_meta(project_id, root, generation, updated_at) VALUES (?1,'',1,?2)
             ON CONFLICT(project_id) DO UPDATE SET generation=generation+1, fingerprint='',
             updated_at=excluded.updated_at, atomically_published=atomically_published AND ?3",
            params![project_id, now_millis(), atomic],
        )?;
        Ok(())
    }

    fn write_file(conn: &Connection, f: &IndexedFileRecord) -> Result<(), StorageError> {
        conn.execute(
            "INSERT INTO indexed_files(project_id, relative_path, content_hash, size_bytes, language, component_id, indexed_at)\n             VALUES (?1,?2,?3,?4,?5,?6,?7)\n             ON CONFLICT(project_id, relative_path) DO UPDATE SET content_hash=excluded.content_hash, size_bytes=excluded.size_bytes, language=excluded.language, component_id=excluded.component_id, indexed_at=excluded.indexed_at",
            params![f.project_id, f.relative_path, f.content_hash, f.size_bytes, f.language, f.component_id, f.indexed_at],
        )?;
        Ok(())
    }

    pub fn remove_indexed_file(&self, project_id: &str, relative_path: &str) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::delete_file(&tx, project_id, relative_path)?;
        Self::advance_index(&tx, project_id, true)?;
        tx.commit()?;
        Ok(())
    }

    fn delete_file(conn: &Connection, project_id: &str, relative_path: &str) -> Result<(), StorageError> {
        conn.execute("DELETE FROM indexed_files WHERE project_id=?1 AND relative_path=?2", params![project_id, relative_path])?;
        conn.execute("DELETE FROM project_symbols WHERE project_id=?1 AND path=?2", params![project_id, relative_path])?;
        Ok(())
    }

    pub fn replace_components(&self, project_id: &str, components: &[ComponentRecord]) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::write_components(&tx, project_id, components)?;
        Self::advance_index(&tx, project_id, false)?;
        tx.commit()?;
        Ok(())
    }

    fn write_components(conn: &Connection, project_id: &str, components: &[ComponentRecord]) -> Result<(), StorageError> {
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
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        Self::write_symbols(&tx, project_id, path, symbols)?;
        Self::advance_index(&tx, project_id, false)?;
        tx.commit()?;
        Ok(())
    }

    fn write_symbols(conn: &Connection, project_id: &str, path: &str, symbols: &[SymbolRecord]) -> Result<(), StorageError> {
        conn.execute("DELETE FROM project_symbols WHERE project_id=?1 AND path=?2", params![project_id, path])?;
        let mut stmt = conn.prepare_cached(
            "INSERT INTO project_symbols(project_id, path, line, name, kind, container) VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(project_id,path,line,name) DO NOTHING",
        )?;
        for sym in symbols {
            stmt.execute(params![project_id, path, sym.line, sym.name, sym.kind, sym.container])?;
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

    pub fn set_index_meta(
        &self,
        project_id: &str,
        root: &str,
        generation: i64,
        fingerprint: &str,
    ) -> Result<(), StorageError> {
        Self::write_meta(
            &self.conn.lock().unwrap(),
            project_id,
            root,
            generation,
            fingerprint,
            false,
        )
    }

    fn write_meta(
        conn: &Connection,
        project_id: &str,
        root: &str,
        generation: i64,
        fingerprint: &str,
        published: bool,
    ) -> Result<(), StorageError> {
        conn.execute(
            "INSERT INTO project_index_meta(project_id, root, generation, fingerprint, updated_at, atomically_published)
             VALUES (?1,?2,?3,?4,?5,?6)
             ON CONFLICT(project_id) DO UPDATE SET root=excluded.root, generation=excluded.generation,
             fingerprint=excluded.fingerprint, updated_at=excluded.updated_at, atomically_published=excluded.atomically_published",
            params![project_id, root, generation, fingerprint, now_millis(), published],
        )?;
        Ok(())
    }

    pub fn index_generation(&self, project_id: &str) -> Result<i64, StorageError> {
        Self::generation(&self.conn.lock().unwrap(), project_id)
    }

    fn generation(conn: &Connection, project_id: &str) -> Result<i64, StorageError> {
        let gen: Option<i64> = conn.query_row("SELECT generation FROM project_index_meta WHERE project_id=?1", params![project_id], |r| r.get(0)).optional()?;
        Ok(gen.unwrap_or(0))
    }
}

impl forge_domain::ProjectIndexStore for Storage {
    fn index_checkpoint(
        &self,
        project_id: &str,
        root: &str,
    ) -> Result<(i64, bool), forge_domain::ForgeError> {
        Storage::index_checkpoint(self, project_id, root).map_err(forge_error)
    }

    fn list_indexed_files(
        &self,
        project_id: &str,
    ) -> Result<Vec<forge_domain::IndexedFileRecord>, forge_domain::ForgeError> {
        Storage::list_indexed_files(self, project_id).map_err(forge_error)
    }

    fn publish_index(
        &self,
        update: &forge_domain::IndexUpdate,
    ) -> Result<(), forge_domain::ForgeError> {
        Storage::publish_index(self, update).map_err(forge_error)
    }

    fn find_project_by_root(
        &self,
        root: &str,
    ) -> Result<Option<forge_domain::Project>, forge_domain::ForgeError> {
        Storage::find_project_by_root(self, root).map_err(forge_error)
    }

    fn remove_indexed_file(
        &self,
        project_id: &str,
        relative_path: &str,
    ) -> Result<(), forge_domain::ForgeError> {
        Storage::remove_indexed_file(self, project_id, relative_path).map_err(forge_error)
    }
}
