//! Per-project, disposable index. Queries only see a published generation.
use super::*;
use rusqlite::{params, Connection, OptionalExtension};
use std::fs;
use std::sync::{Mutex, OnceLock, Weak};

mod database;
mod query;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone)]
pub struct GraphProgress {
    pub processed: usize,
    pub total: usize,
    pub path: String,
}

#[derive(Debug, Clone)]
pub struct GraphStatus {
    pub metadata: QueryMetadata,
    pub files: usize,
    pub symbols: usize,
    pub skipped: usize,
    pub updated_at: i64,
    pub changed: usize,
}

impl GraphStatus {
    fn empty() -> Self {
        Self {
            metadata: QueryMetadata {
                source_snapshot: None,
                graph_revision: 0,
                providers: vec!["local".into()],
                freshness: GraphFreshness::Unknown,
                incomplete_reasons: vec![provider::SYNTAX_LIMIT.into()],
            },
            files: 0,
            symbols: 0,
            skipped: 0,
            updated_at: 0,
            changed: 0,
        }
    }
}

struct State {
    status: GraphStatus,
    pending: BTreeSet<String>,
}

type Notifier = dyn Fn(&[String]) + Send + Sync;
type Slots = Arc<Mutex<BTreeMap<PathBuf, Weak<u64>>>>;

pub struct IndexedCodeGraphProvider {
    root: PathBuf,
    cache: PathBuf,
    state: Mutex<State>,
    notifier: OnceLock<Box<Notifier>>,
    slots: Slots,
}

impl IndexedCodeGraphProvider {
    pub fn new(root: PathBuf, cache_dir: PathBuf) -> Self {
        let root = root.canonicalize().unwrap_or(root);
        let mut status = database::published(&cache_dir, &root).unwrap_or_else(GraphStatus::empty);
        if status.metadata.graph_revision != 0 {
            status.metadata.freshness = GraphFreshness::Stale;
        }
        Self {
            root,
            cache: cache_dir,
            state: Mutex::new(State {
                status,
                pending: BTreeSet::new(),
            }),
            notifier: OnceLock::new(),
            slots: Arc::default(),
        }
    }

    pub fn status(&self) -> GraphStatus {
        self.state.lock().unwrap().status.clone()
    }

    pub fn set_notifier(&self, notifier: impl Fn(&[String]) + Send + Sync + 'static) {
        let _ = self.notifier.set(Box::new(notifier));
    }

    pub fn invalidate(&self, paths: &[String]) {
        let mut state = self.state.lock().unwrap();
        state.status.metadata.freshness =
            if paths.is_empty() || state.status.metadata.freshness == GraphFreshness::Stale {
                state.pending.clear();
                GraphFreshness::Stale
            } else {
                state.pending.extend(paths.iter().cloned());
                GraphFreshness::PartiallyStale
            };
        drop(state);
        if let Some(notify) = self.notifier.get() {
            notify(paths);
        }
    }

    pub fn refresh(
        &self,
        rebuild: bool,
        progress: impl FnMut(&GraphProgress) -> bool,
    ) -> Result<GraphStatus, ForgeError> {
        self.update(&[], rebuild, progress)
    }

    pub fn refresh_paths(
        &self,
        paths: &[String],
        progress: impl FnMut(&GraphProgress) -> bool,
    ) -> Result<GraphStatus, ForgeError> {
        self.update(paths, false, progress)
    }

    fn check_root(&self, root: &Path) -> Result<(), ForgeError> {
        if root.canonicalize()? != self.root || !self.root.is_dir() {
            return Err(ForgeError::InvalidInput(
                "code graph belongs to a different workspace".into(),
            ));
        }
        Ok(())
    }

    fn update(
        &self,
        paths: &[String],
        rebuild: bool,
        mut progress: impl FnMut(&GraphProgress) -> bool,
    ) -> Result<GraphStatus, ForgeError> {
        self.check_root(&self.root)?;
        fs::create_dir_all(&self.cache)?;
        // Serialize jobs across processes, but never hold a SQLite write transaction during file IO.
        let guard = fs::File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(self.cache.join("graph.lock"))?;
        guard.lock()?;
        let mut state = self.state.lock().unwrap();
        let mut pending = std::mem::take(&mut state.pending);
        let selection =
            if paths.is_empty() || state.status.metadata.freshness == GraphFreshness::Stale {
                vec![]
            } else {
                pending.extend(paths.iter().cloned());
                pending.into_iter().collect()
            };
        state.status.metadata.freshness = GraphFreshness::Updating;
        let revision = state.status.metadata.graph_revision;
        drop(state);
        let result = database::refresh(
            &self.cache,
            &self.root,
            &selection,
            rebuild,
            revision,
            &mut progress,
        );
        let mut state = self.state.lock().unwrap();
        match result {
            Ok(mut status) => {
                // New events may have arrived after their file was already read.
                if state.status.metadata.freshness != GraphFreshness::Updating {
                    status.metadata.freshness = state.status.metadata.freshness;
                }
                state.status = status.clone();
                Ok(status)
            }
            Err(error) => {
                state.status.metadata.freshness = GraphFreshness::Stale;
                Err(error)
            }
        }
    }

    /// Keep the lease registry alive while a workspace can still use a slot.
    pub fn has_active_slots(&self) -> bool {
        self.slots
            .lock()
            .unwrap()
            .values()
            .any(|lease| lease.strong_count() > 0)
    }

    pub fn revoke_slots(&self) {
        self.slots.lock().unwrap().clear();
    }

    pub fn slot_view(&self, root: PathBuf, generation: u64) -> Arc<dyn CodeGraphProvider> {
        let root = root.canonicalize().unwrap_or(root);
        let mut slots = self.slots.lock().unwrap();
        slots.retain(|_, value| value.strong_count() > 0);
        let token = slots
            .get(&root)
            .and_then(Weak::upgrade)
            .filter(|token| **token == generation)
            .unwrap_or_else(|| Arc::new(generation));
        slots.insert(root.clone(), Arc::downgrade(&token));
        Arc::new(LocalCodeGraphProvider::for_slot(Slot {
            root,
            generation: token,
            slots: self.slots.clone(),
            cache: self.cache.clone(),
            project: self.root.clone(),
        }))
    }
}

pub(crate) struct Slot {
    root: PathBuf,
    generation: Arc<u64>,
    slots: Slots,
    cache: PathBuf,
    project: PathBuf,
}

impl Slot {
    pub fn generation(&self, root: &Path) -> Result<u64, ForgeError> {
        self.check(root)?;
        Ok(*self.generation)
    }

    pub fn check(&self, root: &Path) -> Result<(), ForgeError> {
        let current = self
            .slots
            .lock()
            .unwrap()
            .get(&self.root)
            .and_then(Weak::upgrade);
        if !current.is_some_and(|token| Arc::ptr_eq(&token, &self.generation))
            || root.canonicalize()? != self.root
        {
            return Err(ForgeError::InvalidInput(
                "workspace slot was reused or changed".into(),
            ));
        }
        Ok(())
    }

    pub fn annotate(&self, metadata: &mut QueryMetadata) {
        metadata.graph_revision = *self.generation;
        if self.check(&self.root).is_err() {
            metadata.freshness = GraphFreshness::Stale;
        }
    }

    pub fn matching_symbols(
        &self,
        hashes: &BTreeMap<String, String>,
    ) -> BTreeMap<String, Vec<SymbolInfo>> {
        query::matching_symbols(&self.cache, &self.project, hashes).unwrap_or_default()
    }
}
