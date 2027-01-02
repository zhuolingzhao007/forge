use super::*;
use forge_codegraph::{excluded_path, GraphProgress, GraphStatus};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::time::{Duration, Instant};
pub(super) enum Job {
    Prepare(u64, Option<ProjectAction>),
    Changes(Vec<String>),
}

// A newer check can supersede a generation before it starts or while it's
// scanning. Keep explicit work until it runs, is paused or reports a failure.
#[derive(Default)]
struct Pending {
    initialize: bool,
    rebuild: bool,
}

impl Pending {
    fn merge(&mut self, action: Option<ProjectAction>) {
        match action {
            Some(ProjectAction::ExternalInit) => self.initialize = true,
            Some(ProjectAction::Rebuild) => self.rebuild = true,
            Some(ProjectAction::Pause) => *self = Self::default(),
            _ => {}
        }
    }
}

// Git may read rules above the selected directory. In a linked worktree,
// HEAD/index and info/exclude can also belong to different directories.
fn git_inputs(root: &Path) -> BTreeSet<PathBuf> {
    let mut inputs = BTreeSet::new();
    if root.join(".git").is_dir() || !root.ancestors().any(|dir| dir.join(".git").exists()) {
        return inputs;
    }
    let Some(output) = std::process::Command::new("git")
        .current_dir(root)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .args([
            "rev-parse",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-path",
            "HEAD",
            "--git-path",
            "index",
            "--git-path",
            "info/exclude",
            "--git-path",
            "config",
            "--git-path",
            "config.worktree",
        ])
        .output()
        .ok()
        .filter(|result| result.status.success())
    else {
        return inputs;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let mut paths = text.lines().map(Path::new);
    let Some(top) = paths.next().filter(|dir| root.starts_with(dir)) else {
        return inputs;
    };
    for dir in root
        .ancestors()
        .skip(1)
        .take_while(|dir| dir.starts_with(top))
    {
        inputs.insert(dir.join(".gitignore"));
    }
    if root != top {
        inputs.insert(top.join(".git"));
    }
    inputs.extend(
        paths
            .filter(|p| p.is_absolute() && !p.starts_with(root))
            .map(Path::to_path_buf),
    );
    inputs
}

pub(super) fn spawn(ws: &Arc<Workspace>, recv: mpsc::Receiver<Job>) -> Result<(), ForgeError> {
    let send = ws.send.clone();
    ws.graph.set_notifier(move |paths| {
        let _ = send.send(Job::Changes(paths.to_vec()));
    });
    let send = ws.send.clone();
    ws.external.set_notifier(move |paths| {
        let _ = send.send(Job::Changes(paths.to_vec()));
    });
    let weak = Arc::downgrade(ws);
    let root = ws.root.clone();
    let cache = ws
        .cache
        .parent()
        .and_then(Path::parent)
        .unwrap()
        .to_path_buf();
    std::thread::Builder::new()
        .name("project-prepare".into())
        .spawn(move || {
            let handle = weak.clone();
            let watched = root.clone();
            let inputs = git_inputs(&root);
            // Watch parents so creation and atomic replacement both deliver events.
            let parents: BTreeSet<_> = inputs
                .iter()
                .filter_map(|path| path.parent().map(Path::to_path_buf))
                .collect();
            let mut extra_error = None;
            let watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
                if let Some(ws) = handle.upgrade() {
                    if let Some(paths) = changes(&watched, &cache, &inputs, event) {
                        ws.invalidate(&paths);
                    }
                }
            })
            .and_then(|mut watcher| {
                let mut paths = watcher.paths_mut();
                paths.add(&root, RecursiveMode::Recursive)?;
                for dir in parents {
                    if let Err(error) = paths.add(&dir, RecursiveMode::NonRecursive) {
                        extra_error = Some(error);
                    }
                }
                paths.commit()?;
                Ok(watcher)
            });
            let watch_error = watcher.as_ref().err().or(extra_error.as_ref());
            let mut pending = Pending::default();
            while let Ok(job) = recv.recv() {
                let Some(ws) = weak.upgrade() else { break };
                let mut prepare = None;
                let mut full = false;
                let mut paths = BTreeSet::new();
                let start = Instant::now();
                let mut next = Some(job);
                while let Some(job) = next {
                    match job {
                        Job::Prepare(generation, action) => {
                            prepare = Some(generation);
                            pending.merge(action);
                        }
                        Job::Changes(changed) => {
                            full |= changed.is_empty();
                            if !full {
                                paths.extend(changed);
                            }
                            full |= paths.len() > 512;
                        }
                    }
                    if start.elapsed() > Duration::from_millis(300) {
                        break;
                    }
                    next = if prepare.is_some() {
                        recv.try_recv().ok()
                    } else {
                        recv.recv_timeout(Duration::from_millis(80)).ok()
                    };
                }
                let mut state = ws.state.lock().unwrap();
                if let Some(generation) = prepare {
                    if generation != state.generation {
                        continue;
                    }
                    full = true;
                } else {
                    if state.generation == 0
                        || matches!(
                            state.phase,
                            ProjectPhase::Unavailable | ProjectPhase::Starting
                        )
                    {
                        continue;
                    }
                    if state.phase == ProjectPhase::Paused
                        && !full
                        && !paths.iter().any(|p| discovery::is_manifest(p))
                    {
                        continue;
                    }
                    state.generation += 1;
                }
                let mut overview = state.clone();
                drop(state);
                if let Err(e) = ws.check_root(&overview) {
                    pending = Pending::default();
                    overview.phase = ProjectPhase::Unavailable;
                    overview.issues = vec![e.to_string()];
                    overview.freshness = GraphFreshness::Stale;
                    ws.publish(overview);
                    continue;
                }
                let paths: Vec<_> = paths.into_iter().collect();
                if full || paths.iter().any(|p| discovery::is_manifest(p)) {
                    overview
                        .issues
                        .retain(|issue| issue.starts_with("项目偏好读取失败"));
                    if let Some(e) = watch_error {
                        overview
                            .issues
                            .push(format!("文件监听不可用，请重新检查项目：{e}"));
                    }
                    if let Err(e) = discovery::inspect(&ws.root, &mut overview) {
                        overview.issues.push(e.to_string());
                    }
                }
                if overview.phase != ProjectPhase::Paused {
                    overview.phase = ProjectPhase::Scanning;
                    overview.freshness = GraphFreshness::Updating;
                    overview.recent = paths.iter().take(8).cloned().collect();
                    if !ws.publish(overview.clone()) {
                        continue;
                    }
                    let result =
                        ws.update(&mut overview, &pending, if full { &[] } else { &paths });
                    if result.is_ok() {
                        pending = Pending::default();
                    }
                    if let Err(e) = ws.check_root(&overview) {
                        overview.phase = ProjectPhase::Unavailable;
                        overview.issues = vec![e.to_string()];
                        overview.freshness = GraphFreshness::Stale;
                    } else {
                        match result {
                            Ok(status) => {
                                overview.phase = if status.files == 0 {
                                    ProjectPhase::Empty
                                } else {
                                    ProjectPhase::Ready
                                };
                                overview.revision = status.metadata.graph_revision;
                                overview.freshness = status.metadata.freshness;
                                overview.files = status.files;
                                overview.total = status.files + status.skipped;
                                overview.symbols = status.symbols;
                                overview.skipped = status.skipped;
                                overview.current_path.clear();
                            }
                            Err(e) => {
                                overview.phase = ProjectPhase::Failed;
                                overview.freshness = GraphFreshness::Stale;
                                overview.issues.push(e.to_string());
                            }
                        }
                    }
                }
                if ws.publish(overview) {
                    pending = Pending::default();
                }
            }
        })?;
    Ok(())
}

// None means irrelevant. An empty set requests reconciliation, including after dropped events.
fn changes(
    root: &Path,
    cache: &Path,
    inputs: &BTreeSet<PathBuf>,
    event: notify::Result<Event>,
) -> Option<Vec<String>> {
    let Ok(event) = event else {
        return Some(vec![]);
    };
    if event.need_rescan() {
        return Some(vec![]);
    }
    if event.kind.is_access() {
        return None;
    }
    let mut paths = Vec::new();
    for path in event.paths {
        if inputs.contains(&path) {
            return Some(vec![]);
        }
        if cache.starts_with(root)
            && path.starts_with(cache)
            && (cache != root
                || path.starts_with(cache.join("projects"))
                || path
                    .file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("forge.db")))
        {
            continue;
        }
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let Some(name) = rel.to_str() else {
            return Some(vec![]);
        };
        if matches!(
            name,
            ".git/HEAD"
                | ".git/index"
                | ".git"
                | ".git/info/exclude"
                | ".git/config"
                | ".git/config.worktree"
        ) {
            return Some(vec![]);
        }
        if excluded_path(rel) {
            continue;
        }
        if name.is_empty()
            || name.ends_with(".gitignore")
            || name.ends_with(".ignore")
            || path.is_dir()
            || matches!(
                event.kind,
                EventKind::Remove(notify::event::RemoveKind::Folder)
            )
        {
            return Some(vec![]);
        }
        paths.push(name.to_string());
    }
    (!paths.is_empty()).then_some(paths)
}

impl Workspace {
    fn check_root(&self, state: &ProjectOverview) -> Result<(), ForgeError> {
        let project = self.projects.project_for_workspace(&state.project_id)?;
        if project.root != state.root {
            return Err(ForgeError::InvalidInput("项目目录已变化".into()));
        }
        Ok(())
    }

    fn publish(&self, mut next: ProjectOverview) -> bool {
        let mut state = self.state.lock().unwrap();
        if state.generation != next.generation {
            return false;
        }
        next.updated_at = now_millis();
        next.collapsed = state.collapsed;
        // Saving a preference can clear this issue without starting a new scan.
        next.issues
            .retain(|issue| !issue.starts_with("项目偏好读取失败") || state.issues.contains(issue));
        *state = next;
        drop(state);
        (self.changed)();
        true
    }

    fn update(
        &self,
        overview: &mut ProjectOverview,
        pending: &Pending,
        paths: &[String],
    ) -> Result<GraphStatus, ForgeError> {
        if !self.codegraph_enabled() { return Ok(super::disabled::disabled_graph_status(&self.root)); }
        let rebuild = pending.rebuild;
        overview
            .issues
            .retain(|issue| !issue.starts_with("CodeGraph："));
        if overview.provider == ProjectProvider::External {
            let result = self.external.refresh(pending.initialize, rebuild);
            overview.external_available = external::initialized(&self.root);
            match result {
                Ok(status) => {
                    overview.active_provider = ProjectProvider::External;
                    return Ok(status);
                }
                Err(e) => overview
                    .issues
                    .push(format!("CodeGraph：{e}，已使用内置代码图")),
            }
        }
        let reconcile = overview.active_provider != ProjectProvider::Builtin || paths.is_empty();
        overview.active_provider = ProjectProvider::Builtin;
        let progress = |p: &GraphProgress| {
            let mut state = self.state.lock().unwrap();
            if state.generation != overview.generation {
                return false;
            }
            let now = now_millis();
            if now - state.updated_at >= 120 || p.processed == 1 {
                state.files = p.processed;
                state.total = p.total;
                state.current_path = p.path.clone();
                state.updated_at = now;
                drop(state);
                (self.changed)();
            }
            true
        };
        if reconcile {
            self.graph.refresh(rebuild, progress)
        } else {
            self.graph.refresh_paths(paths, progress)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Directory(PathBuf);

    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("forge-watch-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path.canonicalize().unwrap())
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn wait_for(forge: &Forge, project: &Project, revision: u64, files: usize) -> u64 {
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            let state = forge.project_status(project.id.as_str()).unwrap();
            if matches!(state.phase, ProjectPhase::Ready | ProjectPhase::Empty)
                && state.revision > revision
                && state.files == files
            {
                return state.revision;
            }
            assert!(Instant::now() < deadline, "{state:#?}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    #[test]
    fn subdirectory_tracks_parent_ignore_worktree_index_and_common_excludes() {
        let dir = Directory::new();
        let main = dir.0.join("main");
        let linked = dir.0.join("linked");
        fs::create_dir(&main).unwrap();
        let git = |cwd: &Path, args: &[&str]| {
            let output = std::process::Command::new("git")
                .current_dir(cwd)
                .args([
                    "-c",
                    "user.name=Forge",
                    "-c",
                    "user.email=test@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .args(args)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        git(&main, &["init", "-q"]);
        git(&main, &["commit", "--allow-empty", "-m", "initial"]);
        git(
            &main,
            &["worktree", "add", "--detach", linked.to_str().unwrap()],
        );
        let root = linked.join("apps/sub");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("lib.rs"), "fn first() {}\n").unwrap();
        fs::write(root.join("other.rs"), "fn second() {}\n").unwrap();
        let forge = Forge::open(dir.0.join("data")).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let first = wait_for(&forge, &project, 0, 2);
        fs::write(linked.join("apps/.gitignore"), "sub/lib.rs\n").unwrap();
        let ignored = wait_for(&forge, &project, first, 1);
        git(&linked, &["add", "-f", "apps/sub/lib.rs"]);
        let tracked = wait_for(&forge, &project, ignored, 2);
        fs::write(main.join(".git/info/exclude"), "apps/sub/other.rs\n").unwrap();
        wait_for(&forge, &project, tracked, 1);
        forge.workspaces.forget(project.id.as_str());
    }

    #[test]
    fn check_preserves_explicit_operations_and_pause_cancels_them() {
        let mut pending = Pending::default();
        pending.merge(Some(ProjectAction::ExternalInit));
        pending.merge(Some(ProjectAction::Rebuild));
        pending.merge(Some(ProjectAction::Check));
        pending.merge(None);
        assert!(pending.initialize && pending.rebuild);
        pending.merge(Some(ProjectAction::Pause));
        pending.merge(Some(ProjectAction::Resume));
        assert!(!pending.initialize && !pending.rebuild);
    }

    #[test]
    fn a_check_queued_after_a_rebuild_still_publishes_a_new_revision() {
        let dir = Directory::new();
        let root = dir.0.join("root");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("lib.rs"), "fn sample() {}\n").unwrap();
        let forge = Forge::open(dir.0.join("data")).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        let first = wait_for(&forge, &project, 0, 1);
        let ws = forge.workspace(&project).unwrap();
        // Keep both requests ahead of the worker's generation check.
        let mut state = ws.state.lock().unwrap();
        for action in [ProjectAction::Rebuild, ProjectAction::Check] {
            state.phase = ProjectPhase::Starting;
            state.generation += 1;
            ws.send
                .send(Job::Prepare(state.generation, Some(action)))
                .unwrap();
        }
        drop(state);
        let rebuilt = wait_for(&forge, &project, first, 1);
        // Also supersede an in-flight generation while the index writer waits.
        let lock = fs::File::options()
            .read(true)
            .write(true)
            .open(ws.cache.join("graph.lock"))
            .unwrap();
        lock.lock().unwrap();
        let prepare = |action| {
            forge
                .prepare_project(ProjectPrepareRequest {
                    project_id: project.id.to_string(),
                    action: Some(action),
                    provider: None,
                    module: None,
                    collapsed: None,
                })
                .unwrap()
        };
        prepare(ProjectAction::Rebuild);
        let deadline = Instant::now() + Duration::from_secs(6);
        while ws.state.lock().unwrap().phase != ProjectPhase::Scanning {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        prepare(ProjectAction::Check);
        drop(lock);
        wait_for(&forge, &project, rebuilt, 1);
        forge.workspaces.forget(project.id.as_str());
    }
}
