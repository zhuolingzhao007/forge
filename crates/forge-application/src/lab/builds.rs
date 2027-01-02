use super::*;

impl LabService {
    pub async fn build_candidate(
        &self,
        id: &str,
        spec: BuildSpec,
    ) -> Result<LabCandidate, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        if candidate.status != "materialized"
            && candidate.status != "built"
            && candidate.status != "failed"
        {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be materialized before build (status={})",
                candidate.id, candidate.status
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        if !slot.is_dir() {
            return Err(ForgeError::InvalidInput(format!(
                "candidate slot does not exist: {}",
                slot.display()
            )));
        }
        // Keep the build's writable surface to the candidate slot (plus a
        // slot-local TMPDIR). Toolchain/cargo homes are read-only inputs.
        let tmp_dir = slot.join(".forge-tmp");
        std::fs::create_dir_all(&tmp_dir)?;
        let (program, args) = if spec.sandbox {
            let mut sandbox = forge_environment::SandboxSpec::new(vec![slot.clone()])
                .allow_network(spec.allow_network);
            for env_key in ["CARGO_HOME", "RUSTUP_HOME"] {
                if let Some(path) = std::env::var_os(env_key) {
                    sandbox.readable_roots.push(PathBuf::from(path));
                }
            }
            forge_environment::wrap_command(&spec.program, &spec.args, &sandbox)
                .map_err(|e| ForgeError::InvalidInput(e.to_string()))?
        } else {
            (spec.program.clone(), spec.args.clone())
        };
        let mut process = ProcessSpec::new(program, args, slot.clone(), spec.timeout_secs.max(1));
        process.env = spec.env.clone();
        process
            .env
            .entry("TMPDIR".to_string())
            .or_insert_with(|| tmp_dir.to_string_lossy().into_owned());
        // Cargo builds inside Seatbelt need a *writable* CARGO_HOME for `.package-cache`
        // locks while keeping the user's registry/git caches read-only (via symlinks),
        // and a slot-local CARGO_TARGET_DIR so the built binary stays inside the slot.
        // Disable external rustc wrappers (sccache remote sockets) for deterministic offline builds.
        if Path::new(&spec.program)
            .file_name()
            .map(|n| n == "cargo")
            .unwrap_or(false)
        {
            let user_cargo_home = std::env::var_os("CARGO_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")));
            let isolated_home = slot.join(".forge-cargo-home");
            std::fs::create_dir_all(&isolated_home)?;
            if let Some(user_home) = &user_cargo_home {
                for sub in ["registry", "git", "bin"] {
                    let src = user_home.join(sub);
                    let dst = isolated_home.join(sub);
                    if src.exists() && !dst.exists() {
                        #[cfg(unix)]
                        let _ = std::os::unix::fs::symlink(&src, &dst);
                    }
                }
                let cfg = user_home.join("config.toml");
                if cfg.is_file() {
                    let text = std::fs::read_to_string(&cfg).unwrap_or_default();
                    // Drop `target-dir`/`rustc-wrapper` lines so slot-local env always wins.
                    let filtered: String = text
                        .lines()
                        .filter(|l| {
                            let t = l.trim();
                            !t.starts_with("target-dir")
                                && !t.starts_with("rustc-wrapper")
                                && !t.starts_with("[env]")
                        })
                        .collect::<Vec<_>>()
                        .join("\n");
                    let _ = std::fs::write(isolated_home.join("config.toml"), filtered);
                }
                let toolchain_bin = if let Ok(sysroot) =
                    std::process::Command::new(user_home.join("bin/rustc"))
                        .arg("--print")
                        .arg("sysroot")
                        .output()
                {
                    PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim().to_string())
                        .join("bin")
                } else {
                    PathBuf::new()
                };
                let mut path_entries: Vec<PathBuf> = Vec::new();
                if toolchain_bin.is_dir() {
                    path_entries.push(toolchain_bin);
                }
                path_entries.push(user_home.join("bin"));
                for p in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
                    path_entries.push(PathBuf::from(p));
                }
                let path_str = std::env::join_paths(path_entries)
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|_| "/usr/bin:/bin".into());
                process.env.insert("PATH".into(), path_str);
            }
            process.env.insert(
                "CARGO_HOME".into(),
                isolated_home.to_string_lossy().into_owned(),
            );
            process.env.insert(
                "CARGO_TARGET_DIR".into(),
                slot.join("target").to_string_lossy().into_owned(),
            );
            process
                .env
                .insert("CARGO_NET_OFFLINE".into(), "true".into());
            process.env.insert("RUSTC_WRAPPER".into(), String::new());
        }
        let supervisor = ProcessSupervisor::new(Some(self.data_dir.clone()));
        let started = std::time::Instant::now();
        let outcome = supervisor.run(process).await;
        let (mut success, exit_code, stdout, mut stderr, duration_ms, mut error_text) = match outcome {
            Ok(output) => (
                output.exit_code == Some(0),
                output.exit_code,
                output.stdout,
                output.stderr,
                output.duration_ms,
                None,
            ),
            Err(err) => (
                false,
                None,
                String::new(),
                String::new(),
                started.elapsed().as_millis() as u64,
                Some(err.to_string()),
            ),
        };
        let mut desktop_test = None;
        if success && spec.program == "cargo" && spec.args == BuildSpec::default().args {
            match desktop_test_artifact(&slot, &stdout) {
                Ok(artifact) => desktop_test = Some(artifact),
                Err(err) => {
                    success = false;
                    stderr.push_str(&err.to_string());
                    error_text = Some(err.to_string());
                }
            }
        }
        let full_log = format!(
            "$ {} {}\n--- stdout ---\n{}\n--- stderr ---\n{}\n{}",
            spec.program,
            spec.args.join(" "),
            stdout,
            stderr,
            error_text.clone().unwrap_or_default()
        );
        let log_blob = self.objects().put_blob_bytes(full_log.as_bytes())?;
        candidate.build_log_blob = Some(log_blob.to_hex());
        candidate.updated_at = now_millis();
        candidate.status = if success {
            "built".into()
        } else {
            "failed".into()
        };
        candidate.manifest["binary_rel"] = Value::Null;
        candidate.manifest["desktop_ui_build"] = Value::Null;
        let mut manifests = Vec::new();
        if success {
            if let Some(rel) = &spec.binary_rel {
                if let Some(meta) = artifact_metadata(&slot, rel)? {
                    candidate.manifest["binary_rel"] = json!(safe_rel(rel)?);
                    manifests.push(meta);
                } else {
                    candidate.manifest["binary_rel"] = json!(safe_rel(rel)?);
                    candidate.manifest["binary_missing_after_build"] = json!(true);
                }
            }
            for rel in &spec.artifact_paths {
                if let Some(meta) = artifact_metadata(&slot, rel)? {
                    manifests.push(meta);
                }
            }
        }
        candidate.manifest["build"] = json!({
            "program": spec.program,
            "args": spec.args,
            "success": success,
            "exit_code": exit_code,
            "duration_ms": duration_ms,
            "error": error_text,
            "stdout_tail": tail(&stdout, 4000),
            "stderr_tail": tail(&stderr, 4000),
            "log_blob": log_blob.to_hex(),
            "artifacts": manifests,
            "desktop_test": desktop_test,
            "sandboxed": spec.sandbox,
            "network_allowed": spec.allow_network && spec.sandbox,
            "built_at": now_millis(),
        });
        self.storage.update_lab_candidate(&candidate)?;
        Ok(candidate)
    }

    /// Build the candidate's desktop UI (TSX bundle) inside the macOS Seatbelt
    /// sandbox with `nsh build`, writing artifacts to `<slot>/.forge-desktop-ui-out`.
    /// Records the result in the candidate manifest (`desktop_ui_build`).
    pub async fn build_candidate_desktop_ui(&self, id: &str) -> Result<LabCandidate, ForgeError> {
        let mut candidate = self.get_candidate(id)?;
        if !matches!(
            candidate.status.as_str(),
            "built" | "materialized" | "failed"
        ) {
            return Err(ForgeError::InvalidInput(format!(
                "lab candidate {} must be materialized/built before desktop UI build (status={})",
                candidate.id, candidate.status
            )));
        }
        let slot = PathBuf::from(&candidate.slot_path);
        let app_dir = slot.join("apps/desktop/ui");
        if !app_dir.is_dir() {
            return Err(ForgeError::InvalidInput(format!(
                "candidate slot 缺少桌面 UI 目录：{}",
                app_dir.display()
            )));
        }
        let out_dir = slot.join(".forge-desktop-ui-out");
        let _ = std::fs::remove_dir_all(&out_dir);
        std::fs::create_dir_all(&out_dir)?;
        let nsh_bin = find_nsh_binary().ok_or_else(|| {
            ForgeError::InvalidInput("未找到 nsh 可执行文件（构建桌面 UI 需要 nsh）".into())
        })?;
        let tmp_dir = slot.join(".forge-tmp");
        std::fs::create_dir_all(&tmp_dir)?;
        let mut sandbox = forge_environment::SandboxSpec::new(vec![slot.clone()]);
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            for rel in [".nsh", "Library/Caches/nsh"] {
                let p = home.join(rel);
                if p.exists() {
                    sandbox.readable_roots.push(p);
                }
            }
        }
        for env_key in ["CARGO_HOME", "RUSTUP_HOME"] {
            if let Some(path) = std::env::var_os(env_key) {
                sandbox.readable_roots.push(PathBuf::from(path));
            }
        }
        let nsh_program = nsh_bin.to_string_lossy().into_owned();
        let args = vec![
            "build".to_string(),
            "-o".to_string(),
            out_dir.to_string_lossy().into_owned(),
            app_dir.to_string_lossy().into_owned(),
        ];
        let (program, wrapped_args) =
            forge_environment::wrap_command(&nsh_program, &args, &sandbox)
                .map_err(|e| ForgeError::InvalidInput(e.to_string()))?;
        let mut process = ProcessSpec::new(program, wrapped_args, slot.clone(), 300);
        process.env = nsh_build_env(&slot, &nsh_bin);
        process
            .env
            .entry("TMPDIR".to_string())
            .or_insert_with(|| tmp_dir.to_string_lossy().into_owned());
        let supervisor = ProcessSupervisor::new(Some(self.data_dir.clone()));
        let started = std::time::Instant::now();
        let outcome = supervisor.run(process).await;
        let (exit_code, stdout, stderr, duration_ms, error_text) = match outcome {
            Ok(output) => (
                output.exit_code,
                output.stdout,
                output.stderr,
                output.duration_ms,
                None,
            ),
            Err(err) => (
                None,
                String::new(),
                String::new(),
                started.elapsed().as_millis() as u64,
                Some(err.to_string()),
            ),
        };
        let mut artifacts = Vec::new();
        for name in ["bundle.nshc", "bundle.js", "app.json"] {
            let path = out_dir.join(name);
            if path.is_file() {
                let bytes = std::fs::read(&path)?;
                artifacts.push(json!({
                    "name": name,
                    "path": path.to_string_lossy(),
                    "bytes": bytes.len(),
                    "blake3": blake3::hash(&bytes).to_hex().to_string(),
                }));
            }
        }
        let assets_dir = out_dir.join("assets");
        let assets_count = if assets_dir.is_dir() {
            count_files(&assets_dir)
        } else {
            0
        };
        let success = exit_code == Some(0) && out_dir.join("bundle.nshc").is_file();
        let summary = json!({
            "success": success,
            "exit_code": exit_code,
            "duration_ms": duration_ms,
            "error": error_text,
            "stdout_tail": tail(&stdout, 4000),
            "stderr_tail": tail(&stderr, 4000),
            "out_dir": out_dir.to_string_lossy(),
            "artifacts": artifacts,
            "assets_count": assets_count,
            "sandboxed": true,
            "built_at": now_millis(),
        });
        if candidate.manifest["build"]["desktop_test"].is_null() {
            candidate.manifest["build"] = summary.clone();
        }
        candidate.manifest["binary_rel"] = Value::Null;
        candidate.status = if success { "built" } else { "failed" }.into();
        candidate.manifest["desktop_ui_build"] = summary;
        candidate.updated_at = now_millis();
        self.storage.update_lab_candidate(&candidate)?;
        Ok(candidate)
    }
}

pub(crate) fn find_nsh_binary() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("FORGE_NSH_BIN") {
        let p = PathBuf::from(raw);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        for rel in [".nsh/bin/nsh", ".local/bin/nsh"] {
            let p = home.join(rel);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            let p = dir.join("nsh");
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

/// Environment for sandboxed `nsh build`: toolchain PATH, isolated writable
/// CARGO_HOME (registry/git caches symlinked read-only), offline cargo.
pub(crate) fn nsh_build_env(slot: &Path, nsh_bin: &Path) -> BTreeMap<String, String> {
    let mut env = BTreeMap::new();
    let user_cargo_home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")));
    let isolated_home = slot.join(".forge-cargo-home");
    let _ = std::fs::create_dir_all(&isolated_home);
    let mut path_entries: Vec<PathBuf> = Vec::new();
    if let Some(dir) = nsh_bin.parent() {
        path_entries.push(dir.to_path_buf());
    }
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        path_entries.push(home.join(".local/bin"));
    }
    if let Some(user_home) = &user_cargo_home {
        for sub in ["registry", "git", "bin"] {
            let src = user_home.join(sub);
            let dst = isolated_home.join(sub);
            if src.exists() && !dst.exists() {
                #[cfg(unix)]
                let _ = std::os::unix::fs::symlink(&src, &dst);
            }
        }
        let cfg = user_home.join("config.toml");
        if cfg.is_file() {
            let text = std::fs::read_to_string(&cfg).unwrap_or_default();
            let filtered: String = text
                .lines()
                .filter(|l| {
                    let t = l.trim();
                    !t.starts_with("target-dir")
                        && !t.starts_with("rustc-wrapper")
                        && !t.starts_with("[env]")
                })
                .collect::<Vec<_>>()
                .join("\n");
            let _ = std::fs::write(isolated_home.join("config.toml"), filtered);
        }
        let toolchain_bin = if let Ok(sysroot) =
            std::process::Command::new(user_home.join("bin/rustc"))
                .arg("--print")
                .arg("sysroot")
                .output()
        {
            PathBuf::from(String::from_utf8_lossy(&sysroot.stdout).trim().to_string()).join("bin")
        } else {
            PathBuf::new()
        };
        if toolchain_bin.is_dir() {
            path_entries.push(toolchain_bin);
        }
        path_entries.push(user_home.join("bin"));
    }
    for p in ["/usr/bin", "/bin", "/usr/sbin", "/sbin"] {
        path_entries.push(PathBuf::from(p));
    }
    if let Ok(path_str) = std::env::join_paths(path_entries) {
        env.insert("PATH".into(), path_str.to_string_lossy().into_owned());
    }
    env.insert(
        "CARGO_HOME".into(),
        isolated_home.to_string_lossy().into_owned(),
    );
    env.insert("CARGO_NET_OFFLINE".into(), "true".into());
    env.insert("RUSTC_WRAPPER".into(), String::new());
    env
}

pub(crate) fn count_files(dir: &Path) -> usize {
    let mut count = 0;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                count += count_files(&path);
            } else if path.is_file() {
                count += 1;
            }
        }
    }
    count
}

pub(crate) fn copy_dir_files(src: &Path, dst: &Path) -> Result<(), ForgeError> {
    if !src.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if path.is_dir() {
            copy_dir_files(&path, &target)?;
        } else if path.is_file() {
            std::fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

pub(crate) fn tail(text: &str, max_chars: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= max_chars {
        text.to_string()
    } else {
        chars[chars.len() - max_chars..].iter().collect()
    }
}
