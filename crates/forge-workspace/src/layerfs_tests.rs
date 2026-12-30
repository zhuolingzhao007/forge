use super::*;
use crate::MergeWorkspace;
use forge_store::{MissionMerge, Storage};
use std::sync::Arc;

struct Fixture {
    base: PathBuf,
    root: PathBuf,
    layer: LayerFs,
    merge: MergeWorkspace,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // A LayerFS daemon never exits once its root is deleted, so end it first.
        let _ = Command::new("pkill")
            .arg("-f")
            .arg(self.base.join("data/layerfs/root"))
            .status();
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn put(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn sh(dir: &Path, script: &str) {
    let status = Command::new("sh")
        .args(["-ec", script])
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success(), "{script}");
}

/// `None` when this machine has no LayerFS; the caller then has nothing to check.
fn fixture(tag: &str) -> Option<Fixture> {
    let Some(cli) = find_layerfs() else {
        assert!(
            std::env::var_os("FORGE_REQUIRE_LAYERFS").is_none(),
            "FORGE_REQUIRE_LAYERFS is set but layerfs was not found"
        );
        eprintln!("layerfs not installed; skipping {tag}");
        return None;
    };
    let base = std::env::temp_dir().join(format!("forge layerfs {tag} {}", uuid::Uuid::new_v4()));
    let root = base.join("repo");
    put(
        root.join(".gitignore"),
        "node_modules\ntarget\n*.log\n.env\n",
    );
    put(root.join("src/a.txt"), "one\ntwo\nthree\n");
    put(root.join("src/b.txt"), "b\n");
    put(root.join("src/gone.txt"), "gone\n");
    put(root.join(".env"), "SECRET=1\n");
    put(root.join("certs/test.pem"), "committed fixture\n");
    put(
        root.join("node_modules/pkg/dist/index.js"),
        "module.exports = 1\n",
    );
    put(root.join("target/big.o"), "object\n");
    sh(
        &root,
        "git init -q && git add -A && git -c user.email=t@t -c user.name=t commit -qm base",
    );
    let root = root.canonicalize().unwrap();

    let data = base.join("data");
    fs::create_dir_all(&data).unwrap();
    let storage = Arc::new(Storage::open_in_memory().unwrap());
    let project = forge_domain::Project {
        id: forge_domain::ProjectId::from("p"),
        name: "p".into(),
        root: root.to_string_lossy().into_owned(),
        created_at: 1,
        updated_at: 1,
    };
    storage.register_project(&project, None).unwrap();
    let layer = LayerFs::new(cli, &data, &root).unwrap();
    let merge = MergeWorkspace::new(&data, storage);
    Some(Fixture {
        base,
        root,
        layer,
        merge,
    })
}

impl Fixture {
    fn write_back(&self, integration: &Integration) {
        let (workspace, _gc) = self
            .merge
            .prepare(&integration.path, &integration.root, &integration.files)
            .unwrap();
        let merge = MissionMerge {
            mission_id: "m".into(),
            attempt_id: "a".into(),
            project_id: "p".into(),
            generation: 1,
            workspace,
        };
        self.merge.apply(&merge, || Ok(()), || Ok(())).unwrap();
    }

    fn read(&self, rel: &str) -> String {
        fs::read_to_string(self.root.join(rel)).unwrap()
    }
}

fn paths(integration: &Integration) -> Vec<&str> {
    integration
        .files
        .iter()
        .map(|(path, _)| path.as_str())
        .collect()
}

#[test]
fn attempts_get_the_tree_without_secrets_and_return_command_edits() {
    let Some(fx) = fixture("changes") else { return };
    let mut work = fx.layer.acquire().unwrap();
    assert!(work.path().join("node_modules/pkg/dist/index.js").is_file());
    assert!(!work.path().join(".env").exists());
    assert!(work.path().join("certs/test.pem").is_file());
    assert!(!work.path().join("target/big.o").exists());

    // Edits made by commands, not by write tools, must all be reported.
    sh(
        work.path(),
        "printf 'ONE\\ntwo\\nthree\\n' > src/a.txt; rm src/gone.txt; mkdir -p src/new; echo n > src/new/n.txt;
         echo noise > run.log; echo SECRET=2 > .env; mkdir -p target; echo o > target/out.o",
    );
    assert_eq!(
        work.changes(&[]).unwrap(),
        ["src/a.txt", "src/gone.txt", "src/new/n.txt"]
    );
    assert_eq!(
        fx.read("src/a.txt"),
        "one\ntwo\nthree\n",
        "attempt must not touch the user's tree"
    );

    let done = work.integrate().unwrap();
    assert!(!done.rebased);
    fx.write_back(&done);
    assert_eq!(fx.read("src/a.txt"), "ONE\ntwo\nthree\n");
    assert_eq!(fx.read("src/new/n.txt"), "n\n");
    assert!(!fx.root.join("src/gone.txt").exists());
    assert!(!fx.root.join("run.log").exists());
    assert_eq!(fx.read(".env"), "SECRET=1\n");
}

#[test]
fn parallel_attempts_are_verified_on_the_combined_tree() {
    let Some(fx) = fixture("parallel") else {
        return;
    };
    let first = fx.layer.acquire().unwrap();
    let second = fx.layer.acquire().unwrap();
    assert_ne!(first.path(), second.path());
    put(first.path().join("src/a.txt"), "ONE\ntwo\nthree\n");
    put(second.path().join("src/a.txt"), "one\ntwo\nTHREE\n");
    put(second.path().join("src/b.txt"), "B\n");

    let done = first.integrate().unwrap();
    fx.write_back(&done);
    drop(done);

    let done = second.integrate().unwrap();
    assert!(done.rebased);
    assert_eq!(
        fs::read_to_string(done.path.join("src/a.txt")).unwrap(),
        "ONE\ntwo\nTHREE\n"
    );
    assert_eq!(paths(&done), ["src/a.txt", "src/b.txt"]);
    fx.write_back(&done);
    assert_eq!(fx.read("src/a.txt"), "ONE\ntwo\nTHREE\n");
    assert_eq!(fx.read("src/b.txt"), "B\n");
}

#[test]
fn overlapping_edits_conflict_and_user_edits_reach_the_next_attempt() {
    let Some(fx) = fixture("conflict") else {
        return;
    };
    let first = fx.layer.acquire().unwrap();
    let second = fx.layer.acquire().unwrap();
    put(first.path().join("src/b.txt"), "first\n");
    put(second.path().join("src/b.txt"), "second\n");
    let done = first.integrate().unwrap();
    fx.write_back(&done);
    drop(done);
    let error = second.integrate().unwrap_err().to_string();
    assert!(
        error.contains("conflicts with changes merged meanwhile: /src/b.txt"),
        "{error}"
    );
    assert_eq!(fx.read("src/b.txt"), "first\n");

    put(fx.root.join("src/a.txt"), "edited by user\n");
    put(fx.root.join("src/added.txt"), "added\n");
    fs::remove_file(fx.root.join("src/gone.txt")).unwrap();
    let mut next = fx.layer.acquire().unwrap();
    assert_eq!(
        fs::read_to_string(next.path().join("src/a.txt")).unwrap(),
        "edited by user\n"
    );
    assert_eq!(
        fs::read_to_string(next.path().join("src/b.txt")).unwrap(),
        "first\n"
    );
    assert!(next.path().join("src/added.txt").is_file());
    assert!(!next.path().join("src/gone.txt").exists());
    assert!(
        next.changes(&[]).unwrap().is_empty(),
        "synced user edits are not the attempt's changes"
    );
}

#[test]
fn a_dead_daemon_fails_the_attempt_and_the_next_one_recovers() {
    let Some(fx) = fixture("recover") else { return };
    let mut lost = fx.layer.acquire().unwrap();
    // Match the daemon's `--config <root>` argument: open file handles differ between macOS and Linux.
    let home_arg = fx.base.to_str().unwrap().to_string();
    let ps = Command::new("ps")
        .args(["-Ao", "pid=,args="])
        .output()
        .unwrap();
    for line in String::from_utf8_lossy(&ps.stdout).lines() {
        if !line.contains("layerfs-daemon") || !line.contains(&home_arg) {
            continue;
        }
        if let Some(pid) = line.split_whitespace().next() {
            if pid.chars().all(|c| c.is_ascii_digit()) {
                Command::new("kill").args(["-9", pid]).status().unwrap();
            }
        }
    }
    std::thread::sleep(Duration::from_millis(500));
    assert!(lost.changes(&[]).is_err());
    drop(lost);
    let next = fx.layer.acquire().unwrap();
    assert_eq!(
        fs::read_to_string(next.path().join("src/b.txt")).unwrap(),
        "b\n"
    );
}

#[test]
fn a_second_project_shares_the_data_dir() {
    let Some(fx) = fixture("two") else { return };
    let first = fx.layer.acquire().unwrap();
    let root = fx.base.join("other");
    put(root.join("src/c.txt"), "c\n");
    let other = LayerFs::new(find_layerfs().unwrap(), &fx.base.join("data"), &root).unwrap();
    let second = other.acquire().unwrap();
    assert_eq!(
        fs::read_to_string(second.path().join("src/c.txt")).unwrap(),
        "c\n"
    );
    assert!(first.path().join("src/b.txt").is_file());
}

#[test]
fn identical_rewrites_reported_by_tools_count_even_with_absolute_paths() {
    let Some(fx) = fixture("rewrite") else { return };
    let mut work = fx.layer.acquire().unwrap();
    sh(work.path(), "printf 'b\\n' > src/b.txt");
    let absolute = work.path().join("src/b.txt").to_string_lossy().into_owned();
    let resolved = work
        .path()
        .canonicalize()
        .unwrap()
        .join("src/b.txt")
        .to_string_lossy()
        .into_owned();
    let changed = work
        .changes(&[absolute, resolved, "src/b.txt".into(), "/etc/hosts".into()])
        .unwrap();
    assert_eq!(changed, ["src/b.txt"]);
    let done = work.integrate().unwrap();
    assert_eq!(paths(&done), ["src/b.txt"]);
    fx.write_back(&done);
    assert_eq!(fx.read("src/b.txt"), "b\n");
}

#[test]
fn explicit_writes_to_ignored_paths_return_but_command_output_stays_behind() {
    let Some(fx) = fixture("ignored") else { return };
    put(fx.root.join(".gitignore"), "/docs/\n.env\n*.log\n");
    put(fx.root.join("docs/old.md"), "old\n");
    let mut work = fx.layer.acquire().unwrap();
    // As a write tool would, then as a command would.
    put(work.path().join("docs/new.md"), "new\n");
    put(work.path().join("docs/old.md"), "edited\n");
    sh(work.path(), "echo noise > docs/from-command.log");
    let written = ["docs/new.md".to_string(), "./docs/old.md".to_string()];
    assert_eq!(
        work.changes(&written).unwrap(),
        ["docs/new.md", "docs/old.md"]
    );
    let done = work.integrate().unwrap();
    fx.write_back(&done);
    assert_eq!(fx.read("docs/new.md"), "new\n");
    assert_eq!(fx.read("docs/old.md"), "edited\n");
    assert!(!fx.root.join("docs/from-command.log").exists());
    drop(done);

    // The workspace never had the secret, so a write tool must not replace it.
    let mut work = fx.layer.acquire().unwrap();
    put(work.path().join(".env"), "SECRET=2\n");
    work.changes(&[".env".into()]).unwrap();
    let error = work.integrate().unwrap_err().to_string();
    assert!(error.contains("never saw: .env"), "{error}");
    assert_eq!(fx.read(".env"), "SECRET=1\n");
}
