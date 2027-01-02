use super::fingerprint::detected_sccache;
use crate::{CheckResult, VerificationCheck, VerificationOutcome};
use std::path::Path;
use std::time::Instant;

pub(crate) async fn run_check(
    root: &Path,
    check: &VerificationCheck,
    env_config: &forge_environment::ProjectConfig,
    coordinator: &forge_environment::ResourceCoordinator,
    supervisor: &forge_environment::ProcessSupervisor,
) -> CheckResult {
    let started = Instant::now();
    let cwd = root.join(&check.cwd);
    if let Err(reason) = forge_environment::validate_command(env_config, &check.program, &check.args) {
        return CheckResult {
            check_id: check.id.clone(),
            kind: check.kind.clone(),
            outcome: VerificationOutcome::Failed,
            exit_code: None,
            duration_ms: 0,
            stdout_tail: String::new(),
            stderr_tail: String::new(),
            error: Some(reason),
            resource_wait_ms: 0,
            resources: Vec::new(),
            cached: false,
        };
    }
    let keys = coordinator.classify(&check.program, &check.args, &cwd);
    let lease = if keys.is_empty() {
        None
    } else {
        match coordinator.acquire(&keys).await {
            Ok(lease) => Some(lease),
            Err(err) => {
                return CheckResult {
                    check_id: check.id.clone(),
                    kind: check.kind.clone(),
                    outcome: VerificationOutcome::Failed,
                    exit_code: None,
                    duration_ms: started.elapsed().as_millis() as u64,
                    stdout_tail: String::new(),
                    stderr_tail: String::new(),
                    error: Some(format!("resource coordination failed: {err}")),
                    resource_wait_ms: 0,
                    resources: keys.iter().map(|k| k.slot_key()).collect(),
                    cached: false,
                }
            }
        }
    };
    let resource_wait_ms = lease.as_ref().map(|l| l.wait_ms()).unwrap_or(0);
    let resources = lease.as_ref().map(|l| l.keys().to_vec()).unwrap_or_default();
    let mut spec = forge_environment::ProcessSpec::new(
        check.program.clone(),
        check.args.clone(),
        cwd,
        check.timeout_seconds.max(1),
    );
    if matches!(check.program.as_str(), "cargo" | "cargo-nextest")
        && std::env::var_os("RUSTC_WRAPPER").is_none()
        && !spec.env.contains_key("RUSTC_WRAPPER")
    {
        if let Some(sccache) = detected_sccache() {
            spec.env.insert("RUSTC_WRAPPER".into(), sccache.to_string());
        }
    }
    let outcome = supervisor.run(spec).await;
    drop(lease);
    let (outcome, exit_code, stdout_tail, stderr_tail, error) = match outcome {
        Ok(output) => {
            let passed = output.exit_code == Some(0);
            (
                if passed { VerificationOutcome::Passed } else { VerificationOutcome::Failed },
                output.exit_code,
                tail(&output.stdout),
                tail(&output.stderr),
                None,
            )
        }
        Err(forge_environment::ProcessError::Timeout { seconds, .. }) => (
            VerificationOutcome::Failed,
            None,
            String::new(),
            String::new(),
            Some(format!("timed out after {seconds}s")),
        ),
        Err(forge_environment::ProcessError::Spawn { program, message }) => (
            VerificationOutcome::Failed,
            None,
            String::new(),
            String::new(),
            Some(format!("failed to run {program}: {message}")),
        ),
        Err(forge_environment::ProcessError::Io(err)) => (
            VerificationOutcome::Failed,
            None,
            String::new(),
            String::new(),
            Some(format!("failed to run {}: {err}", check.program)),
        ),
    };
    CheckResult {
        check_id: check.id.clone(),
        kind: check.kind.clone(),
        outcome,
        exit_code,
        duration_ms: started.elapsed().as_millis() as u64,
        stdout_tail,
        stderr_tail,
        error,
        resource_wait_ms,
        resources,
        cached: false,
    }
}

fn tail(text: &str) -> String {
    const LIMIT: usize = 4000;
    if text.len() <= LIMIT {
        return text.to_string();
    }
    let mut start = text.len() - LIMIT;
    while start < text.len() && !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}
