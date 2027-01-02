//! One preparation worker per active checkout. Durable records belong to Storage;
//! the graph can always be rebuilt from the registered directory.
mod analysis;
pub mod codemap;
mod disabled;
mod discovery;
pub use discovery::RULE_PATHS;
mod external;
mod rules;
pub use rules::read_text as read_project_text;
mod provider;
#[cfg(test)]
mod tests;
mod worker;

use crate::{Forge, ProjectService};
use forge_codegraph::{CodeGraphProvider, GraphFreshness, IndexedCodeGraphProvider};
use forge_domain::{now_millis, ForgeError, Project};
use forge_protocol::project::*;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

/// Keep first-turn context small and never guess which same-name definition was meant.
pub fn task_evidence(
    graph: &dyn CodeGraphProvider,
    root: &Path,
    prompt: &str,
) -> Vec<(String, String)> {
    let mut seen = std::collections::HashSet::new();
    let explicit = prompt
        .split('`')
        .skip(1)
        .step_by(2)
        .map(str::trim)
        .filter(|word| word.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    let identifiers = prompt
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_')
        .filter(|name| name.contains('_') || name.chars().skip(1).any(|c| c.is_ascii_uppercase()));
    explicit
        .chain(identifiers)
        .filter(|name| (2..=128).contains(&name.len()) && seen.insert(*name))
        .take(3)
        .filter_map(|name| {
            let hits = graph.search(root, name, 2).ok()?;
            let mut exact = hits.iter().filter(|hit| hit.name == name);
            let location = exact.next()?;
            if exact.next().is_some() {
                return None;
            }
            let request = forge_codegraph::GraphContextRequest {
                symbol: name.into(),
                depth: 1,
                max_tokens: Some(250),
                include: vec![],
            };
            let ctx = graph.context_at(root, &request, location).ok()?;
            let references = ctx
                .tests
                .iter()
                .take(3)
                .chain(&ctx.consumers)
                .take(6)
                .map(|r| format!("{}:{}", r.path, r.line))
                .collect::<Vec<_>>();
            let id = format!("project-symbol:{}:{}", ctx.symbol.path, ctx.symbol.line);
            let evidence = format!(
                "{}:{} {} ({})\n{}\nPossible references/tests: {}",
                ctx.symbol.path,
                ctx.symbol.line,
                name,
                ctx.freshness,
                ctx.definition,
                references.join(", ")
            );
            Some((id, evidence))
        })
        .collect()
}

#[derive(Default)]
pub struct WorkspaceRegistry {
    entries: Mutex<VecDeque<Arc<Workspace>>>,
    changed: OnceLock<fn()>,
}

#[derive(Default, Deserialize, Serialize, PartialEq, Clone)]
#[serde(default)]
struct Preferences {
    provider: ProjectProvider,
    paused: bool,
    collapsed: bool,
    module: String,
}

struct Workspace {
    root: PathBuf,
    cache: PathBuf,
    data_dir: PathBuf,
    projects: Arc<ProjectService>,
    graph: IndexedCodeGraphProvider,
    disabled: forge_codegraph::EmptyCodeGraphProvider,
    external: external::ExternalGraph,
    state: Mutex<ProjectOverview>,
    send: mpsc::Sender<worker::Job>,
    changed: fn(),
}

impl Drop for WorkspaceRegistry {
    fn drop(&mut self) {
        for ws in self.entries.get_mut().unwrap() {
            ws.graph.revoke_slots();
        }
    }
}

impl WorkspaceRegistry {
    pub fn set_notifier(&self, notify: fn()) {
        let _ = self.changed.set(notify);
    }

    pub fn forget(&self, project_id: &str) {
        self.entries.lock().unwrap().retain(|ws| {
            let mut state = ws.state.lock().unwrap();
            if state.project_id != project_id {
                return true;
            }
            ws.graph.revoke_slots();
            state.generation += 1;
            state.phase = ProjectPhase::Unavailable;
            false
        });
    }
}

fn initial(project: &Project, prefs: Preferences) -> ProjectOverview {
    ProjectOverview {
        project_id: project.id.to_string(),
        root: project.root.clone(),
        generation: 0,
        revision: 0,
        updated_at: now_millis(),
        phase: if prefs.paused {
            ProjectPhase::Paused
        } else {
            ProjectPhase::Starting
        },
        provider: prefs.provider,
        active_provider: ProjectProvider::Builtin,
        external_available: false,
        replaced: false,
        collapsed: prefs.collapsed,
        git: false,
        modules: vec![],
        module: prefs.module,
        rules: vec![],
        commands: vec![],
        config_draft: String::new(),
        issues: vec![],
        files: 0,
        total: 0,
        symbols: 0,
        skipped: 0,
        current_path: String::new(),
        recent: vec![],
        freshness: GraphFreshness::Unknown,
    }
}

impl Forge {
    /// Whether the built-in `codegraph` plugin is enabled for this data directory.
    pub fn codegraph_enabled(&self) -> bool {
        forge_plugins::PluginRegistry::load(&self.data_dir).is_enabled("codegraph")
    }

    fn workspace(&self, project: &Project) -> Result<Arc<Workspace>, ForgeError> {
        let mut entries = self.workspaces.entries.lock().unwrap();
        if let Some(index) = entries.iter().position(|ws| {
            ws.root == Path::new(&project.root)
                && ws.state.lock().unwrap().project_id == project.id.as_str()
        }) {
            let entry = entries.remove(index).unwrap();
            entries.push_front(entry.clone());
            return Ok(entry);
        }
        let id = project.id.as_str();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        {
            return Err(ForgeError::InvalidInput("无效项目标识".into()));
        }
        let root = PathBuf::from(&project.root);
        let cache = self.data_dir.join("projects").join(id);
        let prefs = fs::read(cache.join("preferences.json"))
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(std::io::Error::other));
        let mut state = match prefs {
            Ok(prefs) => initial(project, prefs),
            Err(error) => {
                let mut state = initial(project, Preferences::default());
                if error.kind() != std::io::ErrorKind::NotFound {
                    state
                        .issues
                        .push(format!("项目偏好读取失败，已使用默认设置：{error}"));
                }
                state
            }
        };
        state.external_available = external::initialized(&root);
        let graph = IndexedCodeGraphProvider::new(root.clone(), cache.clone());
        if self.codegraph_enabled() {
            let published = graph.status();
            state.revision = published.metadata.graph_revision;
            state.freshness = published.metadata.freshness;
            state.files = published.files;
            state.total = published.files + published.skipped;
            state.symbols = published.symbols;
            state.skipped = published.skipped;
        }
        let (send, recv) = mpsc::channel();
        let ws = Arc::new(Workspace {
            projects: self.projects.clone(),
            external: external::ExternalGraph::new(root.clone()),
            root,
            cache,
            data_dir: self.data_dir.clone(),
            state: Mutex::new(state),
            graph,
            disabled: forge_codegraph::EmptyCodeGraphProvider::new(),
            send,
            changed: self.workspaces.changed.get().copied().unwrap_or(|| {}),
        });
        worker::spawn(&ws, recv)?;
        entries.push_front(ws.clone());
        while entries.len() > 4 {
            // A running conversation may still own its provider after switching projects.
            if let Some(i) = entries.iter().enumerate().rev().find_map(|(i, old)| {
                (i > 0 && Arc::strong_count(old) == 1 && !old.graph.has_active_slots()).then_some(i)
            }) {
                entries.remove(i);
            } else {
                break;
            }
        }
        Ok(ws)
    }

    pub fn prepare_project(
        &self,
        request: ProjectPrepareRequest,
    ) -> Result<ProjectOverview, ForgeError> {
        let id = &request.project_id;
        let project = match self.storage.project_for_workspace(id) {
            Ok(p) => p,
            Err(err) => {
                let Some(project) = self
                    .projects
                    .list()?
                    .into_iter()
                    .find(|p| p.id.as_str() == id)
                else {
                    return Err(err.into());
                };
                self.workspaces.forget(id);
                let mut state = initial(&project, Preferences::default());
                state.phase = ProjectPhase::Unavailable;
                state.replaced = matches!(err, forge_store::StorageError::ProjectReplaced);
                state.generation = state.updated_at as u64;
                state.issues.push(err.to_string());
                return Ok(state);
            }
        };
        let ws = self.workspace(&project)?;
        let mut state = ws.state.lock().unwrap();
        let old = Preferences {
            provider: state.provider,
            paused: state.phase == ProjectPhase::Paused,
            collapsed: state.collapsed,
            module: state.module.clone(),
        };
        let mut prefs = old.clone();
        use ProjectAction::*;
        match request.action {
            Some(Pause) => prefs.paused = true,
            Some(Resume | Rebuild | ExternalInit) => prefs.paused = false,
            _ => {}
        }
        if let Some(collapsed) = request.collapsed {
            prefs.collapsed = collapsed;
        }
        if let Some(module) = request.module {
            if !module.is_empty() {
                discovery::module_dir(&ws.root, &module)?;
            }
            prefs.module = module;
        }
        if let Some(provider) = request.provider {
            prefs.provider = provider;
        }
        if request.action == Some(ExternalInit) {
            prefs.provider = ProjectProvider::External;
        }
        if prefs != old {
            rules::atomic_write(
                &ws.cache.join("preferences.json"),
                &serde_json::to_vec(&prefs)?,
                rules::WriteMode::Preferences,
            )?;
            state
                .issues
                .retain(|issue| !issue.starts_with("项目偏好读取失败"));
            state.collapsed = prefs.collapsed;
            state.module = prefs.module.clone();
            state.provider = prefs.provider;
        }
        let active = state.generation > 0
            && matches!(state.phase, ProjectPhase::Starting | ProjectPhase::Scanning);
        let refresh = state.generation == 0
            || old.module != prefs.module
            || old.provider != prefs.provider
            || matches!(
                request.action,
                Some(Check | Rebuild | Resume | ExternalInit)
            )
            || (request.action == Some(Start) && !active);
        if refresh || old.paused != prefs.paused {
            state.generation = (state.generation + 1).max(now_millis() as u64);
            state.current_path.clear();
            if prefs.paused && !old.paused {
                if ws.codegraph_enabled() {
                    match state.active_provider {
                        ProjectProvider::Builtin => ws.graph.invalidate(&[]),
                        ProjectProvider::External => ws.external.invalidate(&[]),
                    }
                }
            }
            state.phase = if prefs.paused {
                ProjectPhase::Paused
            } else {
                ProjectPhase::Starting
            };
            state.freshness = if prefs.paused {
                GraphFreshness::Stale
            } else {
                GraphFreshness::Updating
            };
            ws.send
                .send(worker::Job::Prepare(state.generation, request.action))
                .map_err(|_| ForgeError::Other("项目准备线程已退出".into()))?;
        }
        if prefs != old || refresh {
            state.updated_at = now_millis();
            (ws.changed)();
        }
        Ok(state.clone())
    }

    pub fn project_status(&self, id: &str) -> Result<ProjectOverview, ForgeError> {
        self.prepare_project(ProjectPrepareRequest {
            project_id: id.into(),
            action: None,
            module: None,
            collapsed: None,
            provider: None,
        })
    }

    fn active_workspace(&self, project: &Project) -> Result<Arc<Workspace>, ForgeError> {
        let id = project.id.as_str();
        if self.projects.project_for_workspace(id)?.root != project.root {
            return Err(ForgeError::InvalidInput(
                "项目目录已变化，请重新选择".into(),
            ));
        }
        let ws = self.workspace(project)?;
        // A retry or a Mission can be the first caller after a restart.
        let needs_start = ws.state.lock().unwrap().generation == 0;
        if needs_start && self.project_status(id)?.phase == ProjectPhase::Unavailable {
            return Err(ForgeError::InvalidInput("项目目录不可用".into()));
        }
        Ok(ws)
    }

    pub fn workspace_graph(
        &self,
        project: &Project,
    ) -> Result<Arc<dyn CodeGraphProvider>, ForgeError> {
        if !self.codegraph_enabled() {
            return Ok(Arc::new(forge_codegraph::EmptyCodeGraphProvider::new()));
        }
        Ok(self.active_workspace(project)?)
    }

    pub fn slot_graph(
        &self,
        project: &Project,
        workspace: &Path,
        attempt_id: &str,
    ) -> Result<Arc<dyn CodeGraphProvider>, ForgeError> {
        if !self.codegraph_enabled() {
            return Ok(Arc::new(forge_codegraph::EmptyCodeGraphProvider::new()));
        }
        let ws = self.active_workspace(project)?;
        let hash = blake3::hash(attempt_id.as_bytes());
        let generation = u64::from_le_bytes(hash.as_bytes()[..8].try_into().unwrap());
        Ok(ws.graph.slot_view(workspace.to_path_buf(), generation))
    }

    pub fn workspace_brief(&self, project_id: &str) -> String {
        let Ok(s) = self.project_status(project_id) else {
            return String::new();
        };
        if s.phase == ProjectPhase::Unavailable {
            return String::new();
        }
        discovery::brief(&s)
    }
}
