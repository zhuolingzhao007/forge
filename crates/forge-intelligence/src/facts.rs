//! Per-run fact store: verified, reusable findings that survive across tasks in a run
//! so workers do not rediscover the same project facts.
use forge_domain::now_millis;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Fact {
    pub id: String,
    pub statement: String,
    pub source: String,
    pub verified: bool,
    #[serde(default)]
    pub paths: Vec<String>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FactStore {
    #[serde(default)]
    pub facts: Vec<Fact>,
    #[serde(skip)]
    path: Option<PathBuf>,
    #[serde(skip)]
    seq: u64,
}

impl FactStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn persisted(path: impl Into<PathBuf>) -> Self {
        Self { path: Some(path.into()), ..Self::default() }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        if !path.exists() {
            return Ok(Self::persisted(path));
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut store: Self = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        store.path = Some(path.to_path_buf());
        Ok(store)
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| format!("{}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Add a fact, deduplicated by normalized statement. Returns the existing fact when
    /// the same statement is already known.
    pub fn add(&mut self, statement: &str, source: &str, verified: bool, paths: Vec<String>) -> Fact {
        let normalized = statement.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        if let Some(existing) = self.facts.iter().find(|f| {
            f.statement.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase() == normalized
        }) {
            return existing.clone();
        }
        self.seq += 1;
        let fact = Fact {
            id: format!("fact-{}", self.seq),
            statement: statement.split_whitespace().collect::<Vec<_>>().join(" "),
            source: source.to_string(),
            verified,
            paths,
            created_at_ms: now_millis(),
        };
        self.facts.push(fact.clone());
        fact
    }

    pub fn list(&self) -> &[Fact] {
        &self.facts
    }

    pub fn verified(&self) -> Vec<&Fact> {
        self.facts.iter().filter(|f| f.verified).collect()
    }

    /// Mark facts tied to changed paths unverified so workers don't trust stale data.
    pub fn invalidate_path(&mut self, changed: &str) -> usize {
        let mut invalidated = 0;
        for fact in &mut self.facts {
            if !fact.verified {
                continue;
            }
            let affected = fact.paths.iter().any(|pattern| {
                forge_domain::paths::path_matches(pattern, changed)
                    || pattern == changed
                    || changed.starts_with(pattern.trim_end_matches("/**").trim_end_matches("/*"))
            });
            if affected {
                fact.verified = false;
                invalidated += 1;
            }
        }
        invalidated
    }

    pub fn render_for_prompt(&self, max_facts: usize) -> String {
        let facts: Vec<String> = self
            .verified()
            .into_iter()
            .take(max_facts)
            .map(|f| format!("- {} (source: {}, paths: {})", f.statement, f.source, if f.paths.is_empty() { "-".into() } else { f.paths.join(", ") }))
            .collect();
        if facts.is_empty() {
            String::new()
        } else {
            format!("Verified project facts (reuse; do not re-derive unless files changed):\n{}", facts.join("\n"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_dedups_invalidates_and_persists() {
        let dir = std::env::temp_dir().join(format!(
            "forge-intel-facts-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let path = dir.join("facts.json");
        let mut store = FactStore::persisted(&path);
        let a = store.add("Baye data lives in  app/ext/data/baye_data.json ", "run", true, vec!["app/ext/data/baye_data.json".into()]);
        let b = store.add("baye data lives in app/ext/data/baye_data.json", "other", false, vec![]);
        assert_eq!(a.id, b.id);
        assert_eq!(store.verified().len(), 1);
        store.add("city list is in src/data/cities.ts", "run", true, vec!["src/data/**".into()]);
        store.save().unwrap();
        let mut loaded = FactStore::load(&path).unwrap();
        assert_eq!(loaded.facts.len(), 2);
        assert_eq!(loaded.invalidate_path("src/data/cities.ts"), 1);
        assert_eq!(loaded.verified().len(), 1);
        assert!(loaded.render_for_prompt(5).contains("baye_data.json"));
        assert!(!loaded.render_for_prompt(5).contains("city list"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
