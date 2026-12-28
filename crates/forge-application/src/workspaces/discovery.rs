use super::*;
use forge_domain::VerificationLevel;
use forge_environment::{config::safe_relative, CONFIG_PATH};
use forge_project::MANIFESTS;
use forge_verification::{VerificationCheck, VerificationEngine};
use std::collections::BTreeSet;

pub const RULE_PATHS: [&str; 3] = ["AGENTS.md", "CLAUDE.md", ".agent/memory.md"];

pub(super) fn is_manifest(path: &str) -> bool {
    MANIFESTS
        .iter()
        .chain(RULE_PATHS.iter())
        .any(|m| Path::new(path).ends_with(m))
        || path.ends_with(".agent/providers.toml")
}

pub(super) fn module_dir(root: &Path, module: &str) -> Result<PathBuf, ForgeError> {
    if module == "." {
        return Ok(root.to_owned());
    }
    let dir = root.join(safe_relative(module).map_err(ForgeError::InvalidInput)?);
    if !dir.is_dir()
        || dir.canonicalize()? != dir
        || forge_codegraph::excluded_path(Path::new(module))
    {
        return Err(ForgeError::InvalidInput(format!("模块目录无效：{module}")));
    }
    Ok(dir)
}

pub(super) fn join(module: &str, path: &str) -> String {
    if module == "." {
        path.to_string()
    } else if path == "." {
        module.to_string()
    } else {
        format!("{module}/{path}")
    }
}

pub(super) fn inspect(root: &Path, s: &mut ProjectOverview) -> Result<(), ForgeError> {
    s.git = root.ancestors().any(|dir| dir.join(".git").exists());
    s.external_available = external::initialized(root);
    s.modules.clear();
    s.rules.clear();
    s.commands.clear();
    s.config_draft.clear();
    let mut dirs = BTreeSet::from([".".to_string()]);
    for path in forge_codegraph::workspace_files(root)? {
        if !is_manifest(&path) {
            continue;
        }
        let mut dir = Path::new(&path).parent().unwrap();
        if dir.ends_with(".agent") {
            dir = dir.parent().unwrap();
        }
        if !dir.as_os_str().is_empty() {
            dirs.insert(dir.to_string_lossy().into_owned());
        }
    }
    let components = forge_project::discover_components(root);
    for component in &components {
        dirs.insert(component.root.clone());
    }
    if !s.module.is_empty() {
        dirs.insert(s.module.clone());
    }
    let mut draft = String::new();
    let engine = VerificationEngine::new(None);
    for module in dirs {
        let dir = match module_dir(root, &module) {
            Ok(dir) => dir,
            Err(e) => {
                if module == s.module {
                    s.issues.push(e.to_string());
                }
                continue;
            }
        };
        for file in RULE_PATHS {
            let path = dir.join(file);
            if !path.is_file() || s.rules.len() >= 64 {
                continue;
            }
            match rules::read_text(&path) {
                Ok(text) => s.rules.push(ProjectRule {
                    path: join(&module, file),
                    preview: text.chars().take(1200).collect(),
                }),
                Err(e) => s.issues.push(e.to_string()),
            }
        }
        let unsafe_path = MANIFESTS
            .iter()
            .copied()
            .chain([".agent", ".agent/providers.toml"])
            .any(|name| dir.join(name).is_symlink());
        if unsafe_path {
            s.issues
                .push(format!("{module} 包含符号链接，已跳过该模块的清单"));
            continue;
        }
        let inventory = forge_project::discover(&dir).map_err(ForgeError::InvalidInput)?;
        if inventory.markers.is_empty() && module != "." && module != s.module {
            continue;
        }
        let member = components.iter().find(|c| c.root == module);
        let name = member.map(|c| c.name.clone()).unwrap_or_else(|| {
            dir.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        s.modules.push(ProjectModule {
            path: module.clone(),
            name,
            markers: inventory.markers.clone(),
        });
        if module == "." && dir.join(CONFIG_PATH).exists() {
            s.config_draft = rules::read_text(&dir.join(CONFIG_PATH))?;
        }
        if !s.module.is_empty() && s.module != module {
            continue;
        }
        let report = forge_environment::preflight(&dir);
        for issue in report.errors {
            s.issues.push(format!("{module}：{issue}"));
        }
        if member.is_some()
            && module != "."
            && module != s.module
            && inventory.markers == ["Cargo.toml"]
        {
            continue;
        }
        let mut checks = match engine.plan(&dir, VerificationLevel::L5, &[]) {
            Ok(plan) => plan.checks,
            Err(e) => {
                s.issues.push(format!("{module}：{e}"));
                continue;
            }
        };
        if report.commands == 0 && dir.join("nsh.json").is_file() {
            for (verb, kind) in [("check", "type-check"), ("test", "test")] {
                checks.push(VerificationCheck {
                    id: format!("nsh-{verb}"),
                    program: "nsh".into(),
                    args: vec![verb.into()],
                    cwd: ".".into(),
                    kind: kind.into(),
                    timeout_seconds: 900,
                });
            }
        }
        for check in checks {
            let source = if report.commands > 0 {
                CONFIG_PATH
            } else {
                match check.program.as_str() {
                    "cargo" => "Cargo.toml",
                    "nsh" => "nsh.json",
                    "npm" => "package.json",
                    "swift" => "Package.swift",
                    _ => ".agent/providers.toml",
                }
            };
            let cwd = join(&module, &check.cwd);
            let Ok(workdir) = module_dir(root, &cwd) else {
                s.issues.push(format!("验证目录无效：{cwd}"));
                continue;
            };
            let available =
                forge_environment::preflight::program_available_in(&workdir, &check.program);
            if !available && report.commands == 0 {
                s.issues
                    .push(format!("{module} 缺少工具 {}", check.program));
            }
            let command = forge_environment::CommandConfig {
                id: format!("{}-{}", check.id, s.commands.len() + 1),
                capability: check.kind,
                program: check.program.clone(),
                args: check.args.clone(),
                cwd: cwd.clone(),
                timeout_seconds: check.timeout_seconds,
            };
            draft.push_str("[[commands]]\n");
            draft.push_str(
                &toml::to_string(&command).map_err(|e| ForgeError::Serialization(e.to_string()))?,
            );
            draft.push('\n');
            s.commands.push(ProjectCommand {
                program: check.program,
                args: check.args,
                cwd,
                source: join(&module, source),
                available,
            });
        }
    }
    if !root.join(CONFIG_PATH).exists() {
        s.config_draft = draft;
    }
    Ok(())
}

pub(super) fn brief(s: &ProjectOverview) -> String {
    let mut text = format!(
        "Project overview ({}), graph {:?} r{} {:?}. Verify paths against the current checkout.\n",
        s.project_id, s.active_provider, s.revision, s.freshness
    );
    if s.modules.is_empty() && s.phase == ProjectPhase::Starting {
        let root = Path::new(&s.root);
        let markers = MANIFESTS
            .iter()
            .copied()
            .filter(|name| root.join(name).is_file())
            .collect::<Vec<_>>();
        text.push_str(&format!(
            "Preparing this checkout. Root manifests: {}\n",
            markers.join(", ")
        ));
    }
    if !s.module.is_empty() {
        text.push_str(&format!("Selected module: {}\n", s.module));
    }
    for cmd in s.commands.iter().take(10) {
        text.push_str(&format!(
            "{}: {} {} (cwd {}, {})\n",
            cmd.source,
            cmd.program,
            cmd.args.join(" "),
            cmd.cwd,
            if cmd.available {
                "discovered, unverified"
            } else {
                "missing program"
            }
        ));
    }
    for module in s
        .modules
        .iter()
        .filter(|m| s.module.is_empty() || m.path == s.module)
        .take(40)
    {
        text.push_str(&format!(
            "{}: {} [{}]\n",
            module.path,
            module.name,
            module.markers.join(", ")
        ));
    }
    text.chars().take(2200).collect()
}
