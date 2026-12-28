use super::*;
use std::collections::BTreeSet;

impl Forge {
    /// The host owns model selection. Only send the same bounded materials described in the dialog.
    pub fn analyze_project(
        &self,
        id: &str,
        prompt: impl FnOnce(&str) -> Result<String, ForgeError>,
    ) -> Result<ProjectAnalysis, ForgeError> {
        let state = self.project_status(id)?;
        if matches!(
            state.phase,
            ProjectPhase::Starting | ProjectPhase::Scanning | ProjectPhase::Unavailable
        ) {
            return Err(ForgeError::InvalidInput("请等待项目准备完成".into()));
        }
        let project = self.projects.project_for_workspace(id)?;
        let root = Path::new(&project.root);
        if project.root != state.root {
            return Err(ForgeError::InvalidInput(
                "项目目录已变化，请重新选择".into(),
            ));
        }
        let module = state.module.as_str();
        let scoped = !matches!(module, "" | ".");
        if scoped {
            discovery::module_dir(root, module)?;
        }
        let mut evidence = discovery::brief(&state);
        let mut sources = BTreeSet::new();
        'modules: for item in state
            .modules
            .iter()
            .filter(|item| module.is_empty() || item.path == module)
            .take(40)
        {
            for name in &item.markers {
                let path = discovery::join(&item.path, name);
                if evidence.len() + path.len() > 8_000 {
                    break 'modules;
                }
                evidence.push_str(&format!("\n{path}"));
                sources.insert(path);
            }
        }
        let applies = |rule: &&ProjectRule| {
            module.is_empty()
                || RULE_PATHS.iter().any(|name| {
                    Path::new(module)
                        .ancestors()
                        .any(|dir| dir.join(name) == Path::new(&rule.path))
                })
        };
        for rule in state.rules.iter().filter(applies).take(4) {
            evidence.push_str(&format!("\n{}\n{}", rule.path, rule.preview));
            sources.insert(rule.path.clone());
        }
        for name in ["README.md", "README.zh-CN.md"] {
            let path = if scoped {
                discovery::join(module, name)
            } else {
                name.to_string()
            };
            if let Ok(text) = rules::read_text(&root.join(&path)) {
                evidence.push_str(&format!(
                    "\n{path}\n{}",
                    text.chars().take(3500).collect::<String>()
                ));
                sources.insert(path);
                break;
            }
        }
        let graph = self.workspace_graph(&project)?;
        let mut symbols = graph.search(root, "", 50).unwrap_or_default();
        if scoped {
            symbols.retain(|s| Path::new(&s.path).starts_with(module));
            if symbols.is_empty() {
                // A monorepo's first page may contain no symbols from the chosen module.
                for path in graph
                    .workspace_files(root)?
                    .iter()
                    .filter(|p| Path::new(p).starts_with(module))
                    .take(8)
                {
                    if let Ok(found) = graph.symbols_in_file(root, path) {
                        symbols.extend(found);
                    }
                    if symbols.len() >= 50 {
                        break;
                    }
                }
            }
        }
        for symbol in symbols.into_iter().take(50) {
            let line = format!(
                "\n{}:{} {} {}",
                symbol.path, symbol.line, symbol.kind, symbol.name
            );
            if evidence.len() + line.len() > 40_000 {
                break;
            }
            evidence.push_str(&line);
            sources.insert(symbol.path);
        }
        if sources.is_empty() {
            return Err(ForgeError::InvalidInput(
                "当前项目还没有可分析的清单、规则、说明或源代码".into(),
            ));
        }
        let evidence: String = evidence.chars().take(24_000).collect();
        let content = prompt(&evidence)?;
        let current = self.project_status(id)?;
        if current.root != state.root
            || current.generation != state.generation
            || current.revision != state.revision
            || current.phase == ProjectPhase::Unavailable
        {
            return Err(ForgeError::InvalidInput(
                "分析期间项目已变化，请重新生成".into(),
            ));
        }
        if content.trim().is_empty() {
            return Err(ForgeError::InvalidInput("模型未返回项目分析".into()));
        }
        Ok(ProjectAnalysis {
            project_id: id.to_string(),
            revision: state.revision,
            content,
            sources: sources.into_iter().collect(),
        })
    }
}
