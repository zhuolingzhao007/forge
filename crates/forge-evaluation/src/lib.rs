use forge_domain::now_millis;
use forge_store::{EvaluationRunRecord, Storage};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::process::Command;

pub mod independent;
pub use independent::*;

#[derive(Debug, Clone, Deserialize)]
pub struct FixtureMeta {
    pub id: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_timeout")]
    pub timeout_seconds: u64,
    #[serde(default = "one_repetition")]
    pub repetitions: u32,
}

fn one_repetition() -> u32 {
    1
}

fn default_timeout() -> u64 {
    120
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvalCommand {
    #[serde(default)]
    pub id: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "dot")]
    pub cwd: String,
}

fn dot() -> String {
    ".".into()
}

#[derive(Debug, Clone, Deserialize, Default)]
struct VerificationFile {
    #[serde(default)]
    commands: Vec<EvalCommand>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VariantSpec {
    pub id: String,
    #[serde(default)]
    pub description: String,
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub prompt: String,
}

#[derive(Debug, Clone)]
pub struct Fixture {
    pub dir: PathBuf,
    pub meta: FixtureMeta,
    pub repository: PathBuf,
    pub verification: Vec<EvalCommand>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VariantOutcome {
    pub id: String,
    pub variant_id: String,
    pub success: bool,
    pub duration_ms: u64,
    pub checks: Vec<CheckOutcome>,
    pub output_tail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CheckOutcome {
    pub id: String,
    pub success: bool,
    pub exit_code: Option<i32>,
    pub duration_ms: u64,
    pub output_tail: String,
}

pub fn load_fixture(dir: &Path) -> Result<Fixture, String> {
    let dir = dir.canonicalize().map_err(|e| format!("cannot open fixture {}: {e}", dir.display()))?;
    let meta: FixtureMeta = toml::from_str(
        &std::fs::read_to_string(dir.join("fixture.toml")).map_err(|e| format!("fixture.toml: {e}"))?,
    )
    .map_err(|e| format!("fixture.toml: {e}"))?;
    let verification: VerificationFile = std::fs::read_to_string(dir.join("verification.toml"))
        .ok()
        .and_then(|s| toml::from_str(&s).ok())
        .unwrap_or_default();
    let repository = if dir.join("repository").is_dir() { dir.join("repository") } else { dir.clone() };
    Ok(Fixture { dir, meta, repository, verification: verification.commands })
}

pub fn load_variants(fixture: &Fixture) -> Result<Vec<VariantSpec>, String> {
    let dir = fixture.dir.join("variants");
    if !dir.is_dir() {
        return Err(format!("no variants directory in {}", fixture.dir.display()));
    }
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().map(|e| e == "toml").unwrap_or(false))
        .collect();
    paths.sort();
    let mut variants = Vec::new();
    for path in paths {
        let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
        let v: VariantSpec = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        variants.push(v);
    }
    Ok(variants)
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            if matches!(entry.file_name().to_str(), Some(".git" | "target" | "node_modules")) {
                continue;
            }
            copy_dir(&path, &target)?;
        } else {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

fn expand(text: &str, workspace: &str, prompt: &str) -> String {
    text.replace("{workspace}", workspace).replace("{prompt}", prompt)
}

fn tail(text: &str) -> String {
    let limit = 2000;
    if text.len() <= limit {
        return text.to_string();
    }
    let mut start = text.len() - limit;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

async fn run_command(cwd: &Path, program: &str, args: &[String], timeout: Duration) -> (Option<i32>, bool, String) {
    let output = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .env("CI", "1")
        .env("FORGE_WORKSPACE", cwd)
        .kill_on_drop(true)
        .output();
    match tokio::time::timeout(timeout, output).await {
        Ok(Ok(output)) => {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            (output.status.code(), output.status.success(), tail(&text))
        }
        Ok(Err(err)) => (None, false, format!("failed to start {program}: {err}")),
        Err(_) => (None, false, format!("timed out after {}s", timeout.as_secs())),
    }
}

/// Run one variant in an isolated copy of the fixture repository, then run
/// independent verification commands; persist the evaluation record.
pub async fn run_variant(
    storage: Option<Arc<Storage>>,
    fixture: &Fixture,
    variant: &VariantSpec,
) -> Result<VariantOutcome, String> {
    let started = Instant::now();
    let workdir = std::env::temp_dir().join(format!("forge-eval-{}-{}", fixture.meta.id, uuid::Uuid::new_v4()));
    copy_dir(&fixture.repository, &workdir).map_err(|e| format!("copy fixture: {e}"))?;
    let workspace_str = workdir.to_string_lossy().into_owned();
    let timeout = Duration::from_secs(fixture.meta.timeout_seconds.max(1));

    let args: Vec<String> = variant.args.iter().map(|a| expand(a, &workspace_str, &variant.prompt)).collect();
    let (exit, ok, output) = run_command(&workdir, &variant.program, &args, timeout).await;
    let mut checks = Vec::new();
    let mut all_ok = ok;
    if !output.is_empty() {
        // agent command output is kept as diagnostic only; acceptance comes from verification
    }
    let _ = exit;
    if ok {
        for command in &fixture.verification {
            let cwd = workdir.join(&command.cwd);
            let args: Vec<String> = command.args.iter().map(|a| expand(a, &workspace_str, &variant.prompt)).collect();
            let start = Instant::now();
            let (exit_code, passed, output) = run_command(&cwd, &command.program, &args, timeout).await;
            all_ok &= passed;
            checks.push(CheckOutcome {
                id: if command.id.is_empty() { command.program.clone() } else { command.id.clone() },
                success: passed,
                exit_code,
                duration_ms: start.elapsed().as_millis() as u64,
                output_tail: output,
            });
        }
    }
    let duration_ms = started.elapsed().as_millis() as u64;
    let outcome = VariantOutcome {
        id: uuid::Uuid::new_v4().to_string(),
        variant_id: variant.id.clone(),
        success: all_ok,
        duration_ms,
        checks,
        output_tail: output,
    };
    if let Some(storage) = storage {
        storage
            .insert_evaluation_run(&EvaluationRunRecord {
                id: outcome.id.clone(),
                fixture_id: fixture.meta.id.clone(),
                variant_id: variant.id.clone(),
                success: outcome.success,
                duration_ms: duration_ms as i64,
                result_json: serde_json::to_string(&outcome).unwrap_or_default(),
                created_at: now_millis(),
            })
            .map_err(|e| e.to_string())?;
    }
    let _ = std::fs::remove_dir_all(&workdir);
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_with_variant(script: &str) -> (PathBuf, Fixture, VariantSpec) {
        let dir = std::env::temp_dir().join(format!("forge-eval-fixture-{}-{}", std::process::id(), uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("repository")).unwrap();
        std::fs::create_dir_all(dir.join("variants")).unwrap();
        std::fs::write(dir.join("repository/a.txt"), "base").unwrap();
        std::fs::write(dir.join("fixture.toml"), "id = \"smoke\"\ndescription = \"test\"\ntimeout_seconds = 10\n").unwrap();
        std::fs::write(
            dir.join("verification.toml"),
            "[[commands]]\nid = \"check\"\nprogram = \"test\"\nargs = [\"-f\", \"ok.txt\"]\n",
        )
        .unwrap();
        let variant = VariantSpec {
            id: "pass".into(),
            description: String::new(),
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
            prompt: "do it".into(),
        };
        (dir.clone(), load_fixture(&dir).unwrap(), variant)
    }

    #[tokio::test]
    async fn passes_and_records_successful_variant() {
        let (dir, fixture, variant) = fixture_with_variant("echo ok > ok.txt");
        let storage = Arc::new(Storage::open_in_memory().unwrap());
        let outcome = run_variant(Some(storage.clone()), &fixture, &variant).await.unwrap();
        assert!(outcome.success);
        assert_eq!(outcome.checks.len(), 1);
        assert!(outcome.checks[0].success);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn failing_variant_is_caught_by_acceptance_checks() {
        let (dir, fixture, variant) = fixture_with_variant("echo nope > other.txt");
        let outcome = run_variant(None, &fixture, &variant).await.unwrap();
        assert!(!outcome.success);
        assert!(!outcome.checks[0].success);
        let _ = std::fs::remove_dir_all(dir);
    }
}
