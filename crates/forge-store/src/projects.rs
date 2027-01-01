use super::*;
use rusqlite::TransactionBehavior;
use std::fs;
use std::time::UNIX_EPOCH;

const MISSING: &str = "项目目录已失效，请重新定位";

// A rename preserves the file identity. Branches, remotes and working-tree
// contents can all change independently of the directory being registered.
fn file_id(metadata: &fs::Metadata) -> Result<String, StorageError> {
    let birth = metadata
        .created()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(format!(
            "{}:{}:{}",
            metadata.dev(),
            metadata.ino(),
            birth.unwrap_or_default().as_nanos()
        ))
    }
    #[cfg(not(unix))]
    {
        birth
            .map(|time| time.as_nanos().to_string())
            .ok_or_else(|| StorageError::InvalidValue("无法确认项目目录身份".into()))
    }
}

struct WorkspaceIdentity {
    directory: String,
    git: Option<String>,
    created_ms: Option<i64>,
}

impl WorkspaceIdentity {
    fn read(root: &str) -> Result<Self, StorageError> {
        let path = Path::new(root);
        let missing = || StorageError::InvalidValue(format!("{MISSING} ({root})"));
        let metadata = path.metadata().map_err(|_| missing())?;
        if !metadata.is_dir() || path.canonicalize().map_err(|_| missing())? != path {
            return Err(missing());
        }
        let git = match path.join(".git").metadata() {
            Ok(metadata) => Some(file_id(&metadata)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        Ok(Self {
            directory: file_id(&metadata)?,
            git,
            created_ms: metadata
                .created()
                .ok()
                .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
                .map(|duration| duration.as_millis() as i64),
        })
    }
}

struct Registration {
    project: Project,
    directory: Option<String>,
    git: Option<String>,
    detached: bool,
}

impl Registration {
    fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            project: map_project(row)?,
            directory: row.get(5)?,
            git: row.get(6)?,
            detached: row.get(7)?,
        })
    }

    fn matches(&self, actual: &WorkspaceIdentity) -> bool {
        match &self.directory {
            // Historical registrations lack an identity. A new directory born
            // after the registration cannot be the original one.
            None => actual
                .created_ms
                .is_none_or(|created| created <= self.project.created_at),
            Some(id) => id == &actual.directory && (self.git.is_none() || self.git == actual.git),
        }
    }

    fn verify(&self, conn: &Connection, actual: &WorkspaceIdentity) -> Result<(), StorageError> {
        if self.detached {
            return Err(StorageError::InvalidValue(MISSING.into()));
        }
        if !self.matches(actual) {
            return Err(StorageError::ProjectReplaced);
        }
        if self.directory.is_none() || self.git != actual.git {
            // First legacy activation, or git init in a previously plain folder.
            let changed = conn.execute(
                "UPDATE projects SET directory_id=?3, git_id=?4 WHERE id=?1 AND root=?2
                 AND (directory_id IS NULL OR directory_id=?3) AND (git_id IS NULL OR git_id=?4)",
                params![
                    self.project.id.as_str(),
                    self.project.root,
                    actual.directory,
                    actual.git
                ],
            )?;
            if changed != 1 {
                return Err(StorageError::ProjectReplaced);
            }
        }
        Ok(())
    }
}

fn by_id(conn: &Connection, id: &str) -> Result<Registration, StorageError> {
    conn.query_row(
        "SELECT id, name, root, created_at, updated_at, directory_id, git_id, detached_root IS NOT NULL
         FROM projects WHERE id=?1", [id], Registration::read,
    ).optional()?.ok_or_else(|| StorageError::InvalidValue(format!("项目不存在 ({id})")))
}

fn by_root(conn: &Connection, root: &str) -> Result<Option<Registration>, StorageError> {
    Ok(conn.query_row(
        "SELECT id, name, root, created_at, updated_at, directory_id, git_id, detached_root IS NOT NULL
         FROM projects WHERE root=?1 AND detached_root IS NULL", [root], Registration::read,
    ).optional()?)
}

fn ensure_idle(conn: &Connection, id: &str) -> Result<(), StorageError> {
    let active: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM runs r JOIN run_leases l ON l.run_id=r.id
             WHERE r.project_id=?1 AND r.status NOT IN ('completed','failed','cancelled') AND l.expires_at>?2)
             OR EXISTS(SELECT 1 FROM missions m JOIN mission_leases l ON l.mission_id=m.id
             WHERE m.project_id=?1 AND m.status IN ('running','paused') AND l.expires_at>?2)",
        params![id, now_millis()], |row| row.get(0),
    )?;
    if active {
        return Err(StorageError::InvalidValue(
            "项目仍有未结束的任务，请先结束任务".into(),
        ));
    }
    Ok(())
}

// Context Mode historically uses canonical paths. Move both halves of its index
// with the binding so a new occupant of that path cannot read the old history.
fn move_context(tx: &rusqlite::Transaction<'_>, old: &str, new: &str) -> Result<(), StorageError> {
    tx.execute(
        "UPDATE context_sources SET scope=?2 WHERE scope=?1",
        [old, new],
    )?;
    tx.execute(
        "UPDATE context_chunks SET scope=?2 WHERE scope=?1",
        [old, new],
    )?;
    Ok(())
}

impl Storage {
    pub fn project_for_workspace(&self, id: &str) -> Result<Project, StorageError> {
        let record = by_id(&self.conn.lock().unwrap(), id)?;
        if record.detached {
            return Err(StorageError::InvalidValue(MISSING.into()));
        }
        self.verify_registered_root(id, &record.project.root)
    }

    pub fn find_project_by_root(&self, root: &str) -> Result<Option<Project>, StorageError> {
        let Some(record) = by_root(&self.conn.lock().unwrap(), root)? else {
            return Ok(None);
        };
        self.verify_registered_root(record.project.id.as_str(), root)
            .map(Some)
    }

    fn verify_registered_root(&self, id: &str, root: &str) -> Result<Project, StorageError> {
        // Filesystem access happens outside the connection lock. Another
        // process may rebind or detach the project while reading the directory.
        let actual = WorkspaceIdentity::read(root)?;
        let conn = self.conn.lock().unwrap();
        let current = by_id(&conn, id)?;
        if current.project.root != root {
            return Err(StorageError::InvalidValue(
                "项目绑定已改变，请重新选择".into(),
            ));
        }
        current.verify(&conn, &actual)?;
        Ok(current.project)
    }

    /// Compare and register under a single writer lock, including other Forge processes.
    pub fn register_project(
        &self,
        candidate: &Project,
        replace_id: Option<&str>,
    ) -> Result<Project, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let actual = WorkspaceIdentity::read(&candidate.root)?;
        let existing = by_root(&tx, &candidate.root)?;
        if let Some(id) = replace_id {
            let old = existing
                .filter(|r| r.project.id.as_str() == id)
                .ok_or_else(|| StorageError::InvalidValue("项目绑定已改变，请重新选择".into()))?;
            if old.matches(&actual) {
                return Err(StorageError::InvalidValue("目录仍属于原项目".into()));
            }
            ensure_idle(&tx, id)?;
            let detached = format!("forge:detached:{id}");
            tx.execute(
                "UPDATE projects SET detached_root=root, root=?2 WHERE id=?1",
                [id, &detached],
            )?;
            move_context(&tx, &old.project.root, &detached)?;
        } else if let Some(current) = existing {
            current.verify(&tx, &actual)?;
            tx.execute(
                "UPDATE projects SET archived_at = NULL, updated_at = ?2 WHERE id=?1",
                params![current.project.id.as_str(), now_millis()],
            )?;
            tx.commit()?;
            return Ok(current.project);
        }
        let moved: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM projects WHERE directory_id=?1 AND (git_id IS NULL OR git_id IS ?2))",
            params![actual.directory, actual.git], |row| row.get(0),
        )?;
        if moved {
            return Err(StorageError::InvalidValue(
                "该目录已登记，请重新定位原项目".into(),
            ));
        }
        tx.execute(
            "INSERT INTO projects(id, name, root, created_at, updated_at, directory_id, git_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                candidate.id.as_str(),
                candidate.name,
                candidate.root,
                candidate.created_at,
                candidate.updated_at,
                actual.directory,
                actual.git
            ],
        )?;
        tx.commit()?;
        Ok(candidate.clone())
    }

    pub fn rebind_project(&self, id: &str, root: &str) -> Result<Project, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let actual = WorkspaceIdentity::read(root)?;
        let old = by_id(&tx, id)?;
        if !old.matches(&actual) || (old.directory.is_none() && old.project.root != root) {
            return Err(StorageError::InvalidValue(
                "无法确认这是原项目目录，请选择原目录或作为新项目打开".into(),
            ));
        }
        if old.project.root != root {
            ensure_idle(&tx, id)?;
            if by_root(&tx, root)?.is_some() {
                return Err(StorageError::InvalidValue("此目录已绑定其他项目".into()));
            }
            move_context(&tx, &old.project.root, root)?;
        }
        let project = tx.query_row(
            "UPDATE projects SET root=?2, directory_id=?3, git_id=?4, detached_root=NULL, updated_at=?5
             WHERE id=?1 RETURNING id, name, root, created_at, updated_at",
            params![id, root, actual.directory, actual.git, now_millis()], map_project,
        )?;
        tx.commit()?;
        Ok(project)
    }

    /// Removes a project from the picker while keeping all of its history and disk files intact.
    pub fn archive_project(&self, id: &str) -> Result<(), StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        by_id(&tx, id)?;
        ensure_idle(&tx, id)?;
        tx.execute(
            "UPDATE projects SET archived_at=?2 WHERE id=?1",
            params![id, now_millis()],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Permanently deletes a project and its database records (history, missions, index, knowledge).
    /// Never touches files on disk. Refuses while the project still has unfinished runs or missions.
    pub fn delete_project(&self, id: &str) -> Result<usize, StorageError> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        by_id(&tx, id)?;
        ensure_idle(&tx, id)?;
        let runs_deleted = crate::project_delete::cascade_project_in_tx(&tx, id)?;
        tx.commit()?;
        self.notify_mission_change(MissionChange::State);
        Ok(runs_deleted)
    }
}
