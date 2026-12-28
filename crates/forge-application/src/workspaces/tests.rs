use super::*;
use std::time::{Duration, Instant};

struct Fixture {
    dir: PathBuf,
    root: PathBuf,
    data: PathBuf,
    forge: Forge,
    project: Project,
}

impl Fixture {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("forge-prepare-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("root")).unwrap();
        let root = dir.join("root").canonicalize().unwrap();
        let data = dir.join("data");
        let forge = Forge::open(&data).unwrap();
        let project = forge.projects.open_project(&root).unwrap();
        Self {
            dir,
            root,
            data,
            forge,
            project,
        }
    }
    fn request(&self, args: serde_json::Value) -> ProjectPrepareRequest {
        let mut args = args;
        args["projectId"] = self.project.id.to_string().into();
        serde_json::from_value(args).unwrap()
    }
    fn prepare(&self, args: serde_json::Value) -> ProjectOverview {
        self.forge.prepare_project(self.request(args)).unwrap()
    }
    fn wait(&self, condition: impl Fn(&ProjectOverview) -> bool) -> ProjectOverview {
        let start = Instant::now();
        loop {
            let state = self.forge.project_status(self.project.id.as_str()).unwrap();
            if condition(&state) {
                return state;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "{state:#?}");
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.forge.workspaces.forget(self.project.id.as_str());
        let _ = fs::remove_dir_all(&self.dir);
    }
}
use serde_json::json;

#[test]
fn activates_empty_folder_watches_changes_persists_pause_and_rechecks_on_resume() {
    let mut f = Fixture::new();
    f.prepare(json!({"action":"start"}));
    f.wait(|s| s.phase == ProjectPhase::Empty);
    fs::write(f.root.join("lib.rs"), "pub fn first() {}\n").unwrap();
    let ready = f.wait(|s| s.phase == ProjectPhase::Ready && s.symbols == 1);
    assert!(f
        .data
        .join("projects")
        .join(f.project.id.as_str())
        .join("graph.db")
        .is_file());
    assert_eq!(fs::read_dir(&f.root).unwrap().count(), 1);
    let collapsed = f.prepare(json!({"collapsed":true}));
    assert_eq!(ready.generation, collapsed.generation);
    f.prepare(json!({"action":"pause"}));
    f.forge = Forge::open(&f.data).unwrap();
    let state = f.prepare(json!({"action":"start"}));
    assert_eq!(state.phase, ProjectPhase::Paused);
    assert!(state.collapsed);
    fs::rename(f.root.join("lib.rs"), f.root.join("other.rs")).unwrap();
    fs::write(f.root.join("other.rs"), "pub fn second() {}\n").unwrap();
    f.prepare(json!({"action":"resume"}));
    let resumed = f.wait(|s| s.phase == ProjectPhase::Ready && s.revision > ready.revision);
    let graph = f.forge.workspace_graph(&f.project).unwrap();
    assert!(graph.search(&f.root, "first", 1).unwrap().is_empty());
    assert_eq!(
        graph.search(&f.root, "second", 1).unwrap()[0].path,
        "other.rs"
    );
    fs::remove_file(f.root.join("other.rs")).unwrap();
    f.wait(|s| s.phase == ProjectPhase::Empty && s.revision > resumed.revision);
}

#[test]
fn module_discovery_handles_missing_optional_config_and_invalid_manifests() {
    let f = Fixture::new();
    fs::write(f.root.join("Cargo.toml"), "[workspace]\nmembers=[]").unwrap();
    fs::create_dir_all(f.root.join("runtime/pi")).unwrap();
    fs::create_dir_all(f.root.join("ui")).unwrap();
    fs::write(f.root.join("ui/nsh.json"), "{}").unwrap();
    fs::write(
        f.root.join("runtime/pi/package.json"),
        r#"{"scripts":{"test":"exit 1"}}"#,
    )
    .unwrap();
    fs::write(f.root.join("AGENTS.md"), "root rules").unwrap();
    fs::write(f.root.join("ui/AGENTS.md"), "ui rules").unwrap();
    let state = f.wait(|s| s.phase == ProjectPhase::Empty);
    assert_eq!(state.rules.len(), 2);
    for (program, cwd) in [("cargo", "."), ("npm", "runtime/pi"), ("nsh", "ui")] {
        assert!(
            state
                .commands
                .iter()
                .any(|c| c.program == program && c.cwd == cwd),
            "{state:#?}"
        );
    }
    assert!(!state.issues.iter().any(|i| i.contains("project.toml")));
    forge_verification::validate_project_config(&state.config_draft).unwrap();
    assert!(f
        .forge
        .prepare_project(f.request(json!({"module":"../"})))
        .is_err());
    f.prepare(json!({"module":"ui"}));
    let scoped = f.wait(|s| s.phase == ProjectPhase::Empty);
    assert!(scoped.commands.iter().all(|c| c.cwd == "ui"));
    fs::create_dir_all(f.root.join(".agent")).unwrap();
    fs::write(f.root.join(".agent/project.toml"), "[broken").unwrap();
    f.prepare(json!({"module":"","action":"check"}));
    f.wait(|s| s.issues.iter().any(|i| i.contains("project.toml")));
}

#[test]
fn rule_confirmation_checks_editor_changes_draft_and_paths() {
    let f = Fixture::new();
    let path = f.root.join("AGENTS.md");
    fs::write(&path, "old\n").unwrap();
    let rule = ProjectRuleRequest {
        project_id: f.project.id.to_string(),
        target: ProjectRuleTarget::Agents,
        content: "new".into(),
    };
    let preview = f.forge.preview_project_rule(&rule).unwrap();
    assert!(preview.diff.contains("+new"));
    let mut request = ProjectRuleApplyRequest {
        rule,
        expected_hash: preview.expected_hash,
    };
    request.rule.content = "different".into();
    assert!(f.forge.apply_project_rule(&request).is_err());
    request.rule.content = "new".into();
    fs::write(&path, "changed\n").unwrap();
    assert!(f.forge.apply_project_rule(&request).is_err());
    request.expected_hash = f
        .forge
        .preview_project_rule(&request.rule)
        .unwrap()
        .expected_hash;
    f.forge.apply_project_rule(&request).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "changed\n\nnew\n");
    assert!(f
        .forge
        .preview_project_rule(&request.rule)
        .unwrap()
        .diff
        .is_empty());
    request.rule.target = ProjectRuleTarget::Config;
    request.rule.content = "[[commands]]\nprogram='test'\n".into();
    assert!(f.forge.preview_project_rule(&request.rule).is_err());
    request.rule.content =
        "[[commands]]\nid='t'\ncapability='test'\nprogram='cargo'\nargs=['test']\n".into();
    request.expected_hash = f
        .forge
        .preview_project_rule(&request.rule)
        .unwrap()
        .expected_hash;
    f.forge.apply_project_rule(&request).unwrap();
    assert_eq!(
        fs::read_to_string(f.root.join(".agent/project.toml")).unwrap(),
        request.rule.content
    );
    #[cfg(unix)]
    {
        fs::rename(f.root.join(".agent"), f.dir.join("shared")).unwrap();
        std::os::unix::fs::symlink(f.dir.join("shared"), f.root.join(".agent")).unwrap();
        assert!(f.forge.preview_project_rule(&request.rule).is_err());
    }
}

#[test]
fn missing_external_index_never_adopts_a_parent_or_creates_one() {
    let f = Fixture::new();
    fs::create_dir(f.dir.join(".codegraph")).unwrap();
    fs::write(f.dir.join(".codegraph/codegraph.db"), "parent").unwrap();
    fs::write(f.root.join("lib.rs"), "pub fn local_only() {}").unwrap();
    f.prepare(json!({"provider":"external"}));
    let state = f.wait(|s| s.phase == ProjectPhase::Ready);
    assert_eq!(state.active_provider, ProjectProvider::Builtin);
    assert!(!state.external_available);
    assert!(!f.root.join(".codegraph").exists());
    assert!(state.issues.iter().any(|s| s.contains("CodeGraph")));
}

#[test]
#[ignore = "requires installed CodeGraph CLI"]
fn external_init_search_impact_and_offline_fallback() {
    let f = Fixture::new();
    fs::write(
        f.root.join("lib.rs"),
        "pub fn beta() -> u32 { 1 }\npub fn alpha() -> u32 { beta() }\n",
    )
    .unwrap();
    f.prepare(json!({"action":"externalInit"}));
    let graph = f.forge.workspace_graph(&f.project).unwrap();
    let s = f.wait(|s| s.phase == ProjectPhase::Ready);
    assert_eq!(s.active_provider, ProjectProvider::External, "{s:#?}");
    assert!(!f
        .data
        .join("projects")
        .join(f.project.id.as_str())
        .join("graph.db")
        .exists());
    assert_eq!(graph.descriptor().id, "codegraph");
    let beta = graph.search(&f.root, "beta", 8).unwrap().remove(0);
    let request = forge_codegraph::GraphContextRequest {
        symbol: "beta".into(),
        depth: 2,
        ..Default::default()
    };
    let result = graph.context_at(&f.root, &request, &beta).unwrap();
    assert_eq!(result.consumers[0].snippet, "alpha");
    assert_eq!(
        graph.impact_at(&f.root, &beta, 2).unwrap().affected_files[0].path,
        "lib.rs"
    );
    assert!(graph.search(&f.dir, "beta", 8).is_err());
    fs::rename(f.root.join(".codegraph"), f.dir.join("offline")).unwrap();
    assert_eq!(graph.search(&f.root, "beta", 8).unwrap()[0].path, "lib.rs");
    f.wait(|s| s.phase == ProjectPhase::Ready && s.active_provider == ProjectProvider::Builtin);
    assert_eq!(graph.descriptor().id, "local");
    assert_eq!(graph.metadata().providers, ["local"]);
    fs::rename(f.dir.join("offline"), f.root.join(".codegraph")).unwrap();
    f.prepare(json!({"action":"check"}));
    f.wait(|s| s.phase == ProjectPhase::Ready && s.active_provider == ProjectProvider::External);
    assert_eq!(graph.descriptor().id, "codegraph");
    assert_eq!(graph.search(&f.root, "beta", 8).unwrap()[0].path, "lib.rs");
}

#[cfg(unix)]
#[test]
fn read_only_project_prepares_without_writing_and_reopens_after_a_missed_edit() {
    use std::os::unix::fs::PermissionsExt;
    let mut f = Fixture::new();
    let path = f.root.join("lib.rs");
    fs::write(&path, "pub fn before() {}\n").unwrap();
    let permissions = fs::metadata(&f.root).unwrap().permissions();
    fs::set_permissions(&f.root, fs::Permissions::from_mode(0o555)).unwrap();
    let state = f.wait(|s| s.phase == ProjectPhase::Ready);
    assert_eq!(state.symbols, 1);
    assert_eq!(fs::read_dir(&f.root).unwrap().count(), 1);
    fs::set_permissions(&f.root, permissions).unwrap();
    f.forge.workspaces.forget(f.project.id.as_str());
    fs::write(&path, "pub fn after_() {}\n").unwrap();
    f.forge = Forge::open(&f.data).unwrap();
    let graph = f.forge.workspace_graph(&f.project).unwrap();
    let start = Instant::now();
    while graph.metadata().graph_revision == state.revision {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        graph.search(&f.root, "after_", 1).unwrap()[0].path,
        "lib.rs"
    );
    assert!(graph.search(&f.root, "before", 1).unwrap().is_empty());
}

#[test]
fn a_live_slot_survives_cache_pressure_and_is_revoked_when_reused_or_forgotten() {
    let f = Fixture::new();
    let slot = f.dir.join("slot");
    fs::create_dir(&slot).unwrap();
    let first = f.forge.slot_graph(&f.project, &slot, "one").unwrap();
    f.wait(|s| s.phase == ProjectPhase::Empty);
    for name in ["b", "c", "d", "e", "f"] {
        let dir = f.dir.join(name);
        fs::create_dir(&dir).unwrap();
        let project = f.forge.projects.open_project(dir).unwrap();
        f.forge.workspace(&project).unwrap();
    }
    assert!(first.workspace_generation(&slot).unwrap().is_some());
    let next = f.forge.slot_graph(&f.project, &slot, "two").unwrap();
    assert!(first.workspace_generation(&slot).is_err());
    assert!(next.workspace_generation(&slot).unwrap().is_some());
    f.forge.workspaces.forget(f.project.id.as_str());
    assert!(next.workspace_generation(&slot).is_err());
}

#[test]
fn malformed_preferences_do_not_block_project_activation() {
    let f = Fixture::new();
    let dir = f.data.join("projects").join(f.project.id.as_str());
    fs::create_dir_all(&dir).unwrap();
    let prefs = dir.join("preferences.json");
    fs::write(&prefs, "{").unwrap();
    let state = f.wait(|s| s.phase == ProjectPhase::Empty);
    assert_eq!(state.provider, ProjectProvider::Builtin);
    assert!(state
        .issues
        .iter()
        .any(|issue| issue.contains("项目偏好读取失败")));
    assert_eq!(fs::read_to_string(&prefs).unwrap(), "{");
    let updated = f.prepare(json!({"collapsed":true}));
    assert!(updated.issues.is_empty());
    assert!(
        serde_json::from_slice::<Preferences>(&fs::read(prefs).unwrap())
            .unwrap()
            .collapsed
    );
}

#[test]
fn task_evidence_includes_quoted_identifiers_once_and_skips_ambiguous_names() {
    let f = Fixture::new();
    fs::write(
        f.root.join("lib.rs"),
        "fn run() {}
fn with_arg() {}
fn same_name() {}
",
    )
    .unwrap();
    fs::write(
        f.root.join("api.rs"),
        "fn same_name() {}
",
    )
    .unwrap();
    let graph = f.forge.workspace_graph(&f.project).unwrap();
    let found = task_evidence(
        graph.as_ref(),
        &f.root,
        "检查 `run`、`with_arg`、with_arg 和 same_name",
    );
    let locations: Vec<_> = found.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(
        locations,
        ["project-symbol:lib.rs:1", "project-symbol:lib.rs:2"]
    );
}

#[test]
fn analysis_uses_the_selected_module_and_rejects_changes_during_generation() {
    let f = Fixture::new();
    fs::create_dir(f.root.join("ui")).unwrap();
    fs::create_dir(f.root.join("api")).unwrap();
    fs::write(f.root.join("AGENTS.md"), "root instructions").unwrap();
    fs::write(f.root.join("api/AGENTS.md"), "api instructions").unwrap();
    fs::write(
        f.root.join("api/main.rs"),
        (0..80)
            .map(|n| format!("fn a_{n}() {{}}\n"))
            .collect::<String>(),
    )
    .unwrap();
    fs::write(f.root.join("ui/AGENTS.md"), "ui instructions").unwrap();
    fs::write(f.root.join("ui/README.md"), "ui docs").unwrap();
    fs::write(f.root.join("ui/lib.rs"), "pub fn z_ui() {}\n").unwrap();
    f.prepare(json!({"module":"ui"}));
    f.wait(|s| s.phase == ProjectPhase::Ready);
    let id = f.project.id.as_str();
    let analysis = f
        .forge
        .analyze_project(id, |evidence| {
            for item in [
                "root instructions",
                "ui instructions",
                "ui docs",
                "ui/lib.rs:1",
                "z_ui",
            ] {
                assert!(evidence.contains(item), "{evidence}");
            }
            assert!(!evidence.contains("api/"));
            Ok("review".into())
        })
        .unwrap();
    assert!(analysis
        .sources
        .iter()
        .all(|s| s == "AGENTS.md" || s.starts_with("ui/")));
    let result = f.forge.analyze_project(id, |_| {
        f.prepare(json!({"module":"api"}));
        Ok("late result".into())
    });
    assert!(matches!(result,Err(ForgeError::InvalidInput(msg)) if msg.contains("项目已变化")));
}

#[test]
fn git_checkout_refreshes_rules_and_symbols_and_drops_the_previous_branch() {
    let f = Fixture::new();
    let git = |args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(&f.root)
            .args([
                "-c",
                "user.name=Forge Test",
                "-c",
                "user.email=fixture@example.invalid",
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
    git(&["init", "-b", "first"]);
    fs::write(f.root.join("lib.rs"), "pub fn on_first() {}\n").unwrap();
    fs::write(f.root.join("AGENTS.md"), "first branch").unwrap();
    git(&["add", "."]);
    git(&["commit", "-m", "initial"]);
    git(&["checkout", "-b", "second"]);
    fs::write(f.root.join("AGENTS.md"), "other branch").unwrap();
    fs::write(f.root.join("lib.rs"), "pub fn on_other() {}\n").unwrap();
    git(&["commit", "-am", "other"]);
    let original = f.wait(|s| s.phase == ProjectPhase::Ready);
    assert_eq!(original.rules[0].preview, "other branch");
    let graph = f.forge.workspace_graph(&f.project).unwrap();
    assert_eq!(graph.search(&f.root, "on_other", 1).unwrap().len(), 1);
    git(&["checkout", "first"]);
    f.wait(|s| {
        s.phase == ProjectPhase::Ready
            && s.revision > original.revision
            && s.rules.iter().any(|r| r.preview == "first branch")
    });
    assert!(graph.search(&f.root, "on_other", 1).unwrap().is_empty());
    assert_eq!(graph.search(&f.root, "on_first", 1).unwrap().len(), 1);
    f.prepare(json!({"action":"pause"}));
    assert_eq!(graph.metadata().freshness, GraphFreshness::Stale);
}
