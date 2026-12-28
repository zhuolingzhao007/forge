use super::*;
use forge_environment::{config::safe_relative, CONFIG_PATH};
use std::io::Write;

const LIMIT: usize = 1024 * 1024;

pub fn read_text(path: &Path) -> Result<String, ForgeError> {
    if !path.is_file() || path.canonicalize()? != path || path.metadata()?.len() > LIMIT as u64 {
        return Err(ForgeError::InvalidInput(format!(
            "文件超限或路径包含符号链接：{}",
            path.display()
        )));
    }
    Ok(fs::read_to_string(path)?)
}

pub(super) enum WriteMode<'a> {
    Preferences,
    Create,
    Replace(&'a str),
}

pub(super) fn atomic_write(
    path: &Path,
    bytes: &[u8],
    mode: WriteMode<'_>,
) -> Result<(), ForgeError> {
    let dir = path
        .parent()
        .ok_or_else(|| ForgeError::InvalidInput("缺少目录".into()))?;
    fs::create_dir_all(dir)?;
    if !matches!(mode, WriteMode::Preferences) && dir.canonicalize()? != dir {
        return Err(conflict());
    }
    let temp = dir.join(format!(".forge-{}.tmp", uuid::Uuid::new_v4()));
    let mut file = fs::File::create_new(&temp)?;
    let result = (|| {
        if let Ok(meta) = path.metadata() {
            file.set_permissions(meta.permissions())?;
        }
        file.write_all(bytes)?;
        file.sync_all()?;
        match mode {
            // Do not overwrite a file created by an editor after the preview.
            WriteMode::Create => {
                fs::hard_link(&temp, path).map_err(|error| {
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        conflict()
                    } else {
                        error.into()
                    }
                })?;
                let _ = fs::remove_file(&temp);
            }
            WriteMode::Replace(old) if read_text(path)? != old => return Err(conflict()),
            _ => fs::rename(&temp, path)?,
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn conflict() -> ForgeError {
    ForgeError::InvalidInput("规则或草稿已变化，请重新预览差异".into())
}

fn validate_config(text: &str, root: &Path) -> Result<(), ForgeError> {
    let config: forge_environment::ProjectConfig =
        toml::from_str(text).map_err(|e| ForgeError::InvalidInput(e.to_string()))?;
    forge_verification::validate_project_config(text)?;
    let mut ids = std::collections::HashSet::new();
    for command in &config.commands {
        if command.id.trim().is_empty()
            || !ids.insert(&command.id)
            || command.program.trim().is_empty()
            || command.capability.trim().is_empty()
        {
            return Err(ForgeError::InvalidInput(
                "命令需有唯一 id、程序和能力".into(),
            ));
        }
        let cwd = root.join(safe_relative(&command.cwd).map_err(ForgeError::InvalidInput)?);
        if !cwd.is_dir() || cwd.canonicalize()? != cwd {
            return Err(ForgeError::InvalidInput(format!(
                "无效工作目录：{}",
                command.cwd
            )));
        }
        forge_environment::validate_command(&config, &command.program, &command.args)
            .map_err(ForgeError::InvalidInput)?;
    }
    Ok(())
}

struct Edit {
    path: PathBuf,
    before: Option<String>,
    after: String,
    preview: ProjectRulePreview,
}

impl Forge {
    fn project_edit(&self, rule: &ProjectRuleRequest) -> Result<Edit, ForgeError> {
        let project = self.projects.project_for_workspace(&rule.project_id)?;
        let root = Path::new(&project.root);
        let name = match rule.target {
            ProjectRuleTarget::Agents => "AGENTS.md",
            ProjectRuleTarget::Config => CONFIG_PATH,
        };
        let path = root.join(name);
        if path.is_symlink() || path.parent().unwrap().is_symlink() {
            return Err(ForgeError::InvalidInput("规则路径不能是符号链接".into()));
        }
        let before = if path.try_exists()? {
            Some(read_text(&path)?)
        } else {
            None
        };
        let old = before.as_deref().unwrap_or_default();
        let content = rule.content.trim();
        if content.is_empty() || content.contains('\0') {
            return Err(ForgeError::InvalidInput("请输入有效的规则文本".into()));
        }
        let after = match rule.target {
            ProjectRuleTarget::Agents if old.contains(content) => old.to_string(),
            ProjectRuleTarget::Agents => {
                let separator = if old.is_empty() || old.ends_with("\n\n") {
                    ""
                } else if old.ends_with('\n') {
                    "\n"
                } else {
                    "\n\n"
                };
                format!("{old}{separator}{content}\n")
            }
            ProjectRuleTarget::Config => {
                validate_config(&rule.content, root)?;
                rule.content.clone()
            }
        };
        if after.len() > LIMIT {
            return Err(ForgeError::InvalidInput("规则文件超过 1 MiB".into()));
        }
        let diff = similar::TextDiff::from_lines(old, &after)
            .unified_diff()
            .header(name, name)
            .to_string();
        let expected_hash =
            blake3::hash(&serde_json::to_vec(&(&project.id, &path, &before, &after))?)
                .to_hex()
                .to_string();
        Ok(Edit {
            path,
            before,
            after,
            preview: ProjectRulePreview {
                diff,
                expected_hash,
            },
        })
    }

    pub fn preview_project_rule(
        &self,
        rule: &ProjectRuleRequest,
    ) -> Result<ProjectRulePreview, ForgeError> {
        Ok(self.project_edit(rule)?.preview)
    }

    pub fn apply_project_rule(&self, request: &ProjectRuleApplyRequest) -> Result<(), ForgeError> {
        let id = &request.rule.project_id;
        let ws = self.workspace(&self.projects.project_for_workspace(id)?)?;
        fs::create_dir_all(&ws.cache)?;
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(ws.cache.join("rules.lock"))?;
        lock.lock()?;
        let edit = self.project_edit(&request.rule)?;
        if edit.preview.expected_hash != request.expected_hash || !edit.path.starts_with(&ws.root) {
            return Err(conflict());
        }
        if edit.preview.diff.is_empty() {
            return Ok(());
        }
        let mode = edit
            .before
            .as_deref()
            .map_or(WriteMode::Create, WriteMode::Replace);
        atomic_write(&edit.path, edit.after.as_bytes(), mode)?;
        let relative = edit
            .path
            .strip_prefix(&ws.root)
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let _ = ws.send.send(worker::Job::Changes(vec![relative]));
        Ok(())
    }
}
