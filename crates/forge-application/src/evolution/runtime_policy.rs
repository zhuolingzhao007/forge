//! L4 runtime/tool/provider configuration consumers (non-security parameters only).
//!
//! Hard boundary: these helpers NEVER read or modify `WritePolicy`, `SandboxTier`,
//! approval gates, allowlists, or credentials. Numeric values are clamped to safe ranges.

use super::*;
use forge_domain::{GLOBAL_SCOPE_ID, GLOBAL_SCOPE_KIND};

impl EvolutionService {
    /// (max_read_chars, default_command_timeout_secs) from promoted `tool/global` config.
    /// Clamped to [2000, 32000] chars and [10, 300] seconds; defaults (16000, 60).
    pub fn tool_runtime_limits(&self) -> (usize, u64) {
        let cfg = self
            .active_config("tool", "global", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .ok()
            .flatten()
            .or_else(|| {
                self.active_config("tool", "default", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
                    .ok()
                    .flatten()
            })
            .unwrap_or(Value::Null);
        let max_read_chars = cfg
            .get("max_read_chars")
            .and_then(|v| v.as_u64())
            .map(|n| n.clamp(2_000, 32_000) as usize)
            .unwrap_or(16_000);
        let timeout_secs = cfg
            .get("default_command_timeout_secs")
            .or_else(|| cfg.get("command_timeout_secs"))
            .and_then(|v| v.as_u64())
            .map(|n| n.clamp(10, 300))
            .unwrap_or(60);
        (max_read_chars, timeout_secs)
    }

    /// Preferred default model (`provider::model`) from promoted `provider/global` config.
    /// Callers must still verify the model exists in the user's configured models list.
    pub fn preferred_default_model(&self) -> Option<String> {
        let cfg = self
            .active_config("provider", "global", GLOBAL_SCOPE_KIND, GLOBAL_SCOPE_ID)
            .ok()
            .flatten()?;
        let raw = cfg
            .get("preferred_model")
            .or_else(|| cfg.get("default_model"))
            .and_then(|v| v.as_str())
            .map(str::trim)?;
        let (provider, model) = raw.split_once("::")?;
        if provider.is_empty() || model.is_empty() || provider == "auto" || model == "auto" {
            return None;
        }
        Some(format!("{provider}::{model}"))
    }

    /// Concurrency cap from promoted `runtime_component` config (`max_concurrency`), clamped 1..=16.
    pub fn max_concurrency_cap(&self) -> Option<usize> {
        let cfg = self
            .active_config(
                "runtime_component",
                "runtime",
                GLOBAL_SCOPE_KIND,
                GLOBAL_SCOPE_ID,
            )
            .ok()
            .flatten()
            .or_else(|| {
                self.active_config(
                    "runtime_component",
                    "global",
                    GLOBAL_SCOPE_KIND,
                    GLOBAL_SCOPE_ID,
                )
                .ok()
                .flatten()
            })?;
        if cfg.get("kind").and_then(|v| v.as_str()) == Some("code_patch")
            || cfg.get("code_patch").is_some()
        {
            return None;
        }
        cfg.get("max_concurrency")
            .and_then(|v| v.as_u64())
            .map(|n| n.clamp(1, 16) as usize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_clamp_to_safe_ranges() {
        let dir =
            std::env::temp_dir().join(format!("forge-l4-cfg-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = crate::Forge::open(&dir).unwrap();
        let evo = forge.evolution();
        assert_eq!(evo.tool_runtime_limits(), (16_000, 60));

        let p = evo
            .create_config_candidate(
                None,
                "tool",
                "global",
                json!({"max_read_chars": 999_999, "default_command_timeout_secs": 999_999}),
                "test clamp",
                None,
            )
            .unwrap();
        evo.promote_with_override(
            p.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("test"),
        )
        .unwrap();
        assert_eq!(evo.tool_runtime_limits(), (32_000, 300));

        let p2 = evo
            .create_config_candidate(
                None,
                "provider",
                "global",
                json!({"preferred_model": "auto::auto"}),
                "reject auto model",
                None,
            )
            .unwrap();
        evo.promote_with_override(
            p2.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("test"),
        )
        .unwrap();
        assert!(evo.preferred_default_model().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn set_tools_mutation_writes_revision_and_activates_on_promote() {
        let dir =
            std::env::temp_dir().join(format!("forge-l3-tools-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let forge = crate::Forge::open(&dir).unwrap();
        let evo = forge.evolution();
        let registry = crate::AgentRegistry::new(forge.storage.clone());
        let agent_id = "builtin:general".to_string();
        let base_active = registry.get(&agent_id).unwrap().active_revision;

        let mutation = json!({
            "kind": "set_tools",
            "required": ["read_file", "edit_file"],
            "optional": ["run_command"]
        });
        let proposal = evo
            .create_agent_candidate(None, &agent_id, "收紧工具集", &mutation)
            .unwrap();
        let cand_rev = proposal.candidate_revision.unwrap();
        assert_ne!(cand_rev, base_active);
        assert_eq!(
            registry.get(&agent_id).unwrap().active_revision,
            base_active
        );
        let candidate_rev = registry.revision(&agent_id, cand_rev).unwrap();
        assert!(candidate_rev
            .tools
            .required
            .iter()
            .any(|t| t == "edit_file"));
        assert!(candidate_rev
            .tools
            .optional
            .iter()
            .any(|t| t == "run_command"));

        evo.promote_with_override(
            proposal.id.as_str(),
            Some("tester"),
            GLOBAL_SCOPE_KIND,
            GLOBAL_SCOPE_ID,
            true,
            Some("test tools promotion"),
        )
        .unwrap();
        assert_eq!(registry.get(&agent_id).unwrap().active_revision, cand_rev);
        let _ = std::fs::remove_dir_all(dir);
    }
}
