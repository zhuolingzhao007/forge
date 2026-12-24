use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct SkillManifest {
    #[serde(default)]
    pub id: String,
    #[serde(default = "one")]
    pub version: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub phases: Vec<String>,
    #[serde(default)]
    pub requires_tools: Vec<String>,
    #[serde(default)]
    pub output_schema: Option<String>,
    #[serde(default)]
    pub max_context_tokens: Option<usize>,
    /// Manual-trigger skills are skipped by automatic phase selection and only
    /// injected when explicitly requested (e.g. `/skill-id` in chat).
    #[serde(default)]
    pub manual: bool,
}

fn one() -> String {
    "1.0.0".into()
}

#[derive(Debug, Clone)]
pub struct Skill {
    pub id: String,
    pub version: String,
    pub description: String,
    pub content: String,
    pub phases: Vec<String>,
    pub requires_tools: Vec<String>,
    pub max_context_tokens: usize,
    pub manual: bool,
}

#[derive(Debug, Clone, Default)]
pub struct SkillRegistry {
    pub skills: Vec<Skill>,
}

impl SkillRegistry {
    pub fn load_dir(dir: &Path) -> Result<Self, String> {
        let mut skills = Vec::new();
        if !dir.exists() {
            return Ok(Self { skills });
        }
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .map_err(|e| e.to_string())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .collect();
        entries.sort();
        for path in entries {
            if !path.is_dir() {
                continue;
            }
            let skill_md = path.join("SKILL.md");
            if !skill_md.exists() {
                continue;
            }
            let text = std::fs::read_to_string(&skill_md).map_err(|e| e.to_string())?;
            let (name, description, content) = parse_frontmatter(&text);
            let manifest: SkillManifest = std::fs::read_to_string(path.join("manifest.toml"))
                .ok()
                .and_then(|s| toml::from_str(&s).ok())
                .unwrap_or_default();
            let id = if manifest.id.is_empty() {
                path.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            } else {
                manifest.id.clone()
            };
            skills.push(Skill {
                id,
                version: manifest.version,
                description: description.or(name).unwrap_or_default(),
                content,
                phases: manifest.phases,
                requires_tools: manifest.requires_tools,
                max_context_tokens: manifest.max_context_tokens.unwrap_or(1500),
                manual: manifest.manual,
            });
        }
        Ok(Self { skills })
    }

    pub fn select_for_phase(&self, phase: &str) -> Vec<&Skill> {
        // Explicit phase matches rank before `phases = []` wildcards so a
        // broad catch-all skill never evicts a dedicated default skill.
        let mut explicit: Vec<&Skill> = Vec::new();
        let mut wildcard: Vec<&Skill> = Vec::new();
        for s in self.skills.iter().filter(|s| !s.manual) {
            if s.phases.is_empty() {
                wildcard.push(s);
            } else if s.phases.iter().any(|p| p == phase) {
                explicit.push(s);
            }
        }
        explicit.into_iter().chain(wildcard).collect()
    }

    /// Skill ids for one team worker task: explicit task skills win (ignoring
    /// `verify:<level>` markers); otherwise the default skill for the task kind's
    /// phase, falling back to the implement-phase skill.
    pub fn task_skill_ids(&self, phase: &str, explicit: &[String]) -> Vec<String> {
        let explicit: Vec<String> = explicit
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && !s.starts_with("verify:"))
            .collect();
        if !explicit.is_empty() {
            return explicit;
        }
        if let Some(skill) = self.select_for_phase(phase).into_iter().next() {
            return vec![skill.id.clone()];
        }
        self.select_for_phase("implement")
            .into_iter()
            .next()
            .map(|s| vec![s.id.clone()])
            .unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<&Skill> {
        self.skills.iter().find(|s| s.id == id)
    }

    /// Merge a user data-dir overlay into this registry, replacing skills by id.
    pub fn merge_overlay(&mut self, overlay: SkillRegistry) {
        for skill in overlay.skills {
            if let Some(existing) = self.skills.iter_mut().find(|s| s.id == skill.id) {
                *existing = skill;
            } else {
                self.skills.push(skill);
            }
        }
    }
}

fn parse_frontmatter(text: &str) -> (Option<String>, Option<String>, String) {
    let trimmed = text.trim_start();
    if !trimmed.starts_with("---") {
        return (None, None, text.to_string());
    }
    let rest = &trimmed[3..];
    let Some(end) = rest.find("\n---") else {
        return (None, None, text.to_string());
    };
    let header = &rest[..end];
    let body = rest[end + 4..].trim_start().to_string();
    let mut name = None;
    let mut description = None;
    for line in header.lines() {
        if let Some((k, v)) = line.split_once(':') {
            match k.trim() {
                "name" => name = Some(v.trim().to_string()),
                "description" => description = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }
    (name, description, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_skill_with_frontmatter_and_manifest() {
        let dir = std::env::temp_dir().join(format!(
            "forge-skill-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        let sub = dir.join("review-changes");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            sub.join("SKILL.md"),
            "---\nname: review-changes\ndescription: Review code changes\n---\n# Procedure\n1. Check behavior\n",
        )
        .unwrap();
        std::fs::write(
            sub.join("manifest.toml"),
            "id = \"review-changes\"\nversion = \"1.2.0\"\ncategory = \"review\"\nphases = [\"review\"]\nrequires_tools = [\"read_file\"]\nmax_context_tokens = 500\n",
        )
        .unwrap();
        let reg = SkillRegistry::load_dir(&dir).unwrap();
        assert_eq!(reg.skills.len(), 1);
        let skill = &reg.skills[0];
        assert_eq!(skill.id, "review-changes");
        assert_eq!(skill.version, "1.2.0");
        assert!(skill.content.contains("Check behavior"));
        assert_eq!(reg.select_for_phase("review").len(), 1);
        assert_eq!(reg.select_for_phase("implement").len(), 0);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn explicit_phase_skills_rank_before_wildcard_skills() {
        let sk = |id: &str, phases: Vec<&str>| Skill {
            id: id.to_string(),
            version: "1.0.0".into(),
            description: String::new(),
            content: String::new(),
            phases: phases.into_iter().map(str::to_string).collect(),
            requires_tools: Vec::new(),
            max_context_tokens: 600,
            manual: false,
        };
        let reg = SkillRegistry {
            // Wildcard sorts first alphabetically, must still rank after explicit phase match.
            skills: vec![
                sk("aaa-wildcard", vec![]),
                sk("implement-feature", vec!["implement"]),
            ],
        };
        let ids: Vec<&str> = reg
            .select_for_phase("implement")
            .iter()
            .map(|s| s.id.as_str())
            .collect();
        assert_eq!(ids, vec!["implement-feature", "aaa-wildcard"]);
        assert_eq!(
            reg.task_skill_ids("implement", &[]),
            vec!["implement-feature"]
        );
    }

    #[test]
    fn task_skill_ids_prefer_explicit_and_fall_back_to_the_kind_phase() {
        let dir = std::env::temp_dir().join(format!(
            "forge-task-skill-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        for (id, phases, manual) in [
            ("implement-feature", "[\"implement\"]", false),
            ("model-check", "[\"verify\"]", false),
            ("review-changes", "[\"review\"]", false),
            ("verify-sync", "[]", true),
        ] {
            let sub = dir.join(id);
            std::fs::create_dir_all(&sub).unwrap();
            std::fs::write(
                sub.join("SKILL.md"),
                format!("---\nname: {id}\ndescription: d\n---\nbody\n"),
            )
            .unwrap();
            std::fs::write(
                sub.join("manifest.toml"),
                format!("id = \"{id}\"\nphases = {phases}\nmanual = {manual}\n"),
            )
            .unwrap();
        }
        let reg = SkillRegistry::load_dir(&dir).unwrap();
        assert_eq!(reg.task_skill_ids("verify", &[]), vec!["model-check"]);
        assert_eq!(reg.task_skill_ids("review", &[]), vec!["review-changes"]);
        assert_eq!(reg.task_skill_ids("other", &[]), vec!["implement-feature"]);
        assert_eq!(
            reg.task_skill_ids("implement", &["verify-sync".into()]),
            vec!["verify-sync"]
        );
        // `verify:<level>` markers select the engine, not a prompt skill.
        assert_eq!(
            reg.task_skill_ids("verify", &["verify:L4".into()]),
            vec!["model-check"]
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
