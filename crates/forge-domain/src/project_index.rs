use crate::{ForgeError, Project};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexedFileRecord {
    pub project_id: String,
    pub relative_path: String,
    pub content_hash: String,
    pub size_bytes: i64,
    pub language: Option<String>,
    pub component_id: Option<String>,
    pub indexed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComponentRecord {
    pub project_id: String,
    pub id: String,
    pub name: String,
    pub root: String,
    pub language: Option<String>,
    pub manifest: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolRecord {
    pub project_id: String,
    pub path: String,
    pub line: i64,
    pub name: String,
    pub kind: String,
    pub container: Option<String>,
}

/// One complete, generation-checked project index publication.
#[derive(Debug, Clone)]
pub struct IndexUpdate {
    pub project_id: String,
    pub root: String,
    pub base_generation: i64,
    pub components: Vec<ComponentRecord>,
    pub changed: Vec<(IndexedFileRecord, Vec<SymbolRecord>)>,
    pub removed: Vec<String>,
    pub fingerprint: String,
}

/// Narrow persistence port used by project indexing and invalidation.
pub trait ProjectIndexStore: Send + Sync {
    fn index_checkpoint(&self, project_id: &str, root: &str) -> Result<(i64, bool), ForgeError>;
    fn list_indexed_files(&self, project_id: &str) -> Result<Vec<IndexedFileRecord>, ForgeError>;
    fn publish_index(&self, update: &IndexUpdate) -> Result<(), ForgeError>;
    fn find_project_by_root(&self, root: &str) -> Result<Option<Project>, ForgeError>;
    fn remove_indexed_file(&self, project_id: &str, relative_path: &str) -> Result<(), ForgeError>;
}

impl<T: ProjectIndexStore + ?Sized> ProjectIndexStore for std::sync::Arc<T> {
    fn index_checkpoint(&self, project_id: &str, root: &str) -> Result<(i64, bool), ForgeError> {
        (**self).index_checkpoint(project_id, root)
    }

    fn list_indexed_files(&self, project_id: &str) -> Result<Vec<IndexedFileRecord>, ForgeError> {
        (**self).list_indexed_files(project_id)
    }

    fn publish_index(&self, update: &IndexUpdate) -> Result<(), ForgeError> {
        (**self).publish_index(update)
    }

    fn find_project_by_root(&self, root: &str) -> Result<Option<Project>, ForgeError> {
        (**self).find_project_by_root(root)
    }

    fn remove_indexed_file(
        &self,
        project_id: &str,
        relative_path: &str,
    ) -> Result<(), ForgeError> {
        (**self).remove_indexed_file(project_id, relative_path)
    }
}
