//! W2 agent profiles: logical tiers, tool allowlists and write permissions.
//! Project overrides (`.agent/profiles/*.yaml`) arrive later; built-ins are
//! frozen here and can only be narrowed by project config.

use super::guard::{is_locked, path_in_scope};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode {
    TaskScope,
    RedteamOnly,
    MergeOnly,
    DocsOnly,
    None,
}

#[derive(Debug, Clone, Copy)]
pub struct Profile {
    pub name: &'static str,
    pub tier: &'static str,
    pub write_mode: WriteMode,
    pub bash: &'static str,
    pub submit_tools: &'static [&'static str],
}

pub const PROFILES: &[Profile] = &[
    Profile { name: "product", tier: "strong", write_mode: WriteMode::DocsOnly, bash: "none", submit_tools: &["submit_spec", "ask_user"] },
    Profile { name: "pm", tier: "strong", write_mode: WriteMode::TaskScope, bash: "readonly", submit_tools: &["submit_plan", "submit_acceptance_tests"] },
    Profile { name: "architect", tier: "strong", write_mode: WriteMode::None, bash: "readonly", submit_tools: &["submit_review"] },
    Profile { name: "worker", tier: "mid", write_mode: WriteMode::TaskScope, bash: "sandboxed", submit_tools: &["submit_result", "report_blocked"] },
    Profile { name: "integrator", tier: "strong", write_mode: WriteMode::MergeOnly, bash: "sandboxed", submit_tools: &["submit_merge"] },
    Profile { name: "verifier", tier: "mid", write_mode: WriteMode::None, bash: "sandboxed", submit_tools: &["submit_evidence"] },
    Profile { name: "redteam", tier: "foreign-strong", write_mode: WriteMode::RedteamOnly, bash: "sandboxed", submit_tools: &["submit_attacks"] },
    Profile { name: "triager", tier: "fast", write_mode: WriteMode::None, bash: "none", submit_tools: &["submit_triage"] },
    Profile { name: "replanner", tier: "strong", write_mode: WriteMode::None, bash: "none", submit_tools: &["propose_plan_change"] },
    Profile { name: "judge", tier: "strong", write_mode: WriteMode::None, bash: "none", submit_tools: &["submit_judgement"] },
    Profile { name: "scribe", tier: "fast", write_mode: WriteMode::DocsOnly, bash: "none", submit_tools: &["submit_docs"] },
    Profile { name: "retro", tier: "mid", write_mode: WriteMode::DocsOnly, bash: "none", submit_tools: &["submit_experience"] },
];

pub fn get(name: &str) -> Option<&'static Profile> {
    PROFILES.iter().find(|p| p.name == name)
}

pub fn exists(name: &str) -> bool {
    get(name).is_some()
}

/// Writes follow the profile's mode, declared task scope and default locks.
pub fn allows_write(profile: &str, path: &str, task_scope: &[String]) -> bool {
    let Some(p) = get(profile) else {
        return false;
    };
    if is_locked(path, &[]) {
        return false;
    }
    match p.write_mode {
        WriteMode::TaskScope => path_in_scope(path, task_scope),
        WriteMode::RedteamOnly => path_in_scope(path, &["redteam/**".to_string()]),
        WriteMode::MergeOnly => path_in_scope(path, &["merge/**".to_string()]),
        WriteMode::DocsOnly => path_in_scope(path, &["spec/**".to_string(), "docs/**".to_string(), "delivery/**".to_string()]),
        WriteMode::None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_profiles_cover_design_roles() {
        for name in [
            "product", "pm", "architect", "worker", "integrator", "verifier", "redteam", "triager", "replanner",
            "judge", "scribe", "retro",
        ] {
            assert!(exists(name), "missing profile {name}");
        }
        assert_eq!(get("worker").unwrap().tier, "mid");
        assert_eq!(get("redteam").unwrap().tier, "foreign-strong");
        assert!(!exists("unknown"));
    }

    #[test]
    fn write_modes_are_enforced() {
        let scope = vec!["src/a/**".to_string()];
        assert!(allows_write("worker", "src/a/x.rs", &scope));
        assert!(!allows_write("worker", "src/b/x.rs", &scope));
        assert!(allows_write("worker", "src/a/.git/x", &scope));
        assert!(!allows_write("worker", ".git/config", &scope));
        assert!(!allows_write("worker", ".agent/project.toml", &["**".to_string()]));

        assert!(allows_write("redteam", "redteam/attack1.py", &scope));
        assert!(!allows_write("redteam", "src/a/x.rs", &scope));
        assert!(allows_write("integrator", "merge/result.ts", &scope));
        assert!(allows_write("scribe", "docs/notes.md", &scope));
        assert!(!allows_write("judge", "src/a/x.rs", &scope));
        assert!(!allows_write("unknown", "src/a/x.rs", &scope));
    }
}
