//! Model routing, output-token classification, and variant/skill effectiveness scoring.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ModelTier {
    Fast,
    Standard,
    Strong,
}

impl ModelTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Standard => "standard",
            Self::Strong => "strong",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value.trim().to_ascii_lowercase().as_str() {
            "fast" => Self::Fast,
            "standard" | "balanced" => Self::Standard,
            "strong" | "deep" => Self::Strong,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModelCandidate {
    pub tier: ModelTier,
    pub provider: String,
    pub id: String,
}

impl ModelCandidate {
    pub fn key(&self) -> String {
        format!("{}::{}", self.provider, self.id)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelStats {
    pub requests: u64,
    pub successes: u64,
    pub failures: u64,
    pub retries: u64,
    pub total_latency_ms: u64,
    pub total_input_tokens: u64,
    pub total_output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub last_error: Option<String>,
}

impl ModelStats {
    pub fn avg_latency_ms(&self) -> u64 {
        if self.requests == 0 { 0 } else { self.total_latency_ms / self.requests }
    }
    pub fn tokens_per_sec(&self) -> f64 {
        let secs = self.total_latency_ms as f64 / 1000.0;
        if secs <= 0.0 { 0.0 } else { self.total_output_tokens as f64 / secs }
    }
    pub fn success_rate(&self) -> f64 {
        if self.requests == 0 { 1.0 } else { self.successes as f64 / self.requests as f64 }
    }
    /// Higher is better: correctness first, then measured latency/throughput.
    pub fn score(&self) -> f64 {
        if self.requests == 0 {
            return 0.5;
        }
        let mut score = self.success_rate();
        score -= (self.avg_latency_ms() as f64 / 120_000.0).min(0.35);
        score -= (self.failures as f64 / (self.requests as f64 + 2.0)) * 0.5;
        score += (self.tokens_per_sec() / 200.0).min(0.15);
        score
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelObservation {
    pub success: bool,
    pub latency_ms: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    #[serde(default)]
    pub retry: bool,
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ModelRouter {
    #[serde(default)]
    pub candidates: Vec<ModelCandidate>,
    #[serde(default)]
    pub stats: BTreeMap<String, ModelStats>,
}

impl ModelRouter {
    pub fn new(candidates: Vec<ModelCandidate>) -> Self {
        Self { candidates, stats: BTreeMap::new() }
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<ModelRouter>(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    /// Choose the best candidate for the requested tier using measured stats. Falls
    /// back to adjacent tiers when the requested tier has no candidate.
    pub fn choose(&self, tier: ModelTier) -> Option<ModelCandidate> {
        let order: Vec<ModelTier> = match tier {
            ModelTier::Fast => vec![ModelTier::Fast, ModelTier::Standard, ModelTier::Strong],
            ModelTier::Standard => vec![ModelTier::Standard, ModelTier::Fast, ModelTier::Strong],
            ModelTier::Strong => vec![ModelTier::Strong, ModelTier::Standard, ModelTier::Fast],
        };
        for wanted in order {
            let mut pool: Vec<&ModelCandidate> = self.candidates.iter().filter(|c| c.tier == wanted).collect();
            if pool.is_empty() {
                continue;
            }
            pool.sort_by(|a, b| {
                let sa = self.stats.get(&a.key()).map(|s| s.score()).unwrap_or(0.5);
                let sb = self.stats.get(&b.key()).map(|s| s.score()).unwrap_or(0.5);
                sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.key().cmp(&b.key()))
            });
            return pool.first().cloned().cloned();
        }
        None
    }

    pub fn record(&mut self, candidate: &ModelCandidate, observation: &ModelObservation) {
        let entry = self.stats.entry(candidate.key()).or_default();
        entry.requests += 1;
        if observation.success {
            entry.successes += 1;
        } else {
            entry.failures += 1;
            entry.last_error = observation.error.clone();
        }
        if observation.retry {
            entry.retries += 1;
        }
        entry.total_latency_ms += observation.latency_ms;
        entry.total_input_tokens += observation.input_tokens;
        entry.total_output_tokens += observation.output_tokens;
        entry.cache_read_tokens += observation.cache_read_tokens;
        entry.cache_write_tokens += observation.cache_write_tokens;
    }

    pub fn tier_for_kind(kind: &str) -> ModelTier {
        match kind.to_ascii_lowercase().as_str() {
            "explore" | "verify" | "review" | "test" | "audit" => ModelTier::Fast,
            "design" | "specify" | "integrate" => ModelTier::Strong,
            _ => ModelTier::Standard,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct OutputBreakdown {
    pub tool_call_tokens: u64,
    pub code_tokens: u64,
    pub explanation_tokens: u64,
    pub other_tokens: u64,
}

impl OutputBreakdown {
    pub fn total(&self) -> u64 {
        self.tool_call_tokens + self.code_tokens + self.explanation_tokens + self.other_tokens
    }
}

/// Classify an assistant output into tool-call JSON, code generation, explanation and
/// other tokens using the final text and tool/stop metadata. Estimation is chars/4.
pub fn classify_output(text: &str, tool_call_count: usize, stop_reason: Option<&str>) -> OutputBreakdown {
    let mut in_code = false;
    let mut code_chars = 0usize;
    let mut prose_chars = 0usize;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            code_chars += line.chars().count() + 1;
        } else {
            prose_chars += line.chars().count() + 1;
        }
    }
    let mut breakdown = OutputBreakdown {
        tool_call_tokens: 0,
        code_tokens: (code_chars as u64 + 3) / 4,
        explanation_tokens: (prose_chars as u64 + 3) / 4,
        other_tokens: 0,
    };
    if tool_call_count > 0 && stop_reason == Some("toolUse") {
        // Tool-call payloads are not present in final text; estimate a conservative
        // bound from call count (name + JSON args) unless text was itself code/prose.
        breakdown.tool_call_tokens = (tool_call_count as u64) * 80;
    }
    breakdown
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantObservation {
    pub variant: String,
    pub success: bool,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub wall_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VariantScore {
    pub variant: String,
    pub observations: usize,
    pub success_rate: f64,
    pub avg_requests: f64,
    pub avg_input_tokens: f64,
    pub avg_output_tokens: f64,
    pub avg_wall_ms: f64,
    pub score: f64,
}

/// Evaluate skill/prompt/benchmark variants. Score weights correctness first, then
/// bounded cost terms so a slightly cheaper but failing variant cannot win.
pub fn evaluate_variants(observations: &[VariantObservation]) -> Vec<VariantScore> {
    let mut grouped: BTreeMap<&str, Vec<&VariantObservation>> = BTreeMap::new();
    for obs in observations {
        grouped.entry(obs.variant.as_str()).or_default().push(obs);
    }
    let mut scores: Vec<VariantScore> = grouped
        .into_iter()
        .map(|(variant, items)| {
            let n = items.len() as f64;
            let success_rate = items.iter().filter(|o| o.success).count() as f64 / n;
            let avg_requests = items.iter().map(|o| o.requests as f64).sum::<f64>() / n;
            let avg_input = items.iter().map(|o| o.input_tokens as f64).sum::<f64>() / n;
            let avg_output = items.iter().map(|o| o.output_tokens as f64).sum::<f64>() / n;
            let avg_wall = items.iter().map(|o| o.wall_ms as f64).sum::<f64>() / n;
            let score = success_rate * 100.0
                - avg_requests.min(200.0) * 0.05
                - (avg_input / 1000.0).min(500.0) * 0.02
                - (avg_wall / 1000.0).min(3600.0) * 0.002;
            VariantScore {
                variant: variant.to_string(),
                observations: items.len(),
                success_rate,
                avg_requests,
                avg_input_tokens: avg_input,
                avg_output_tokens: avg_output,
                avg_wall_ms: avg_wall,
                score,
            }
        })
        .collect();
    scores.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.variant.cmp(&b.variant)));
    scores
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(tier: ModelTier, id: &str) -> ModelCandidate {
        ModelCandidate { tier, provider: "magpie".into(), id: id.into() }
    }

    #[test]
    fn router_prefers_successful_fast_candidates_and_falls_back() {
        let mut router = ModelRouter::new(vec![candidate(ModelTier::Fast, "fast-a"), candidate(ModelTier::Fast, "fast-b"), candidate(ModelTier::Strong, "strong-a")]);
        let a = candidate(ModelTier::Fast, "fast-a");
        let b = candidate(ModelTier::Fast, "fast-b");
        router.record(&a, &ModelObservation { success: false, latency_ms: 5000, error: Some("429".into()), ..Default::default() });
        router.record(&a, &ModelObservation { success: false, latency_ms: 5000, error: Some("429".into()), ..Default::default() });
        router.record(&b, &ModelObservation { success: true, latency_ms: 500, output_tokens: 200, ..Default::default() });
        assert_eq!(router.choose(ModelTier::Fast).unwrap().id, "fast-b");
        assert_eq!(router.choose(ModelTier::Standard).unwrap().tier, ModelTier::Fast);
        assert_eq!(router.choose(ModelTier::Strong).unwrap().id, "strong-a");
        let stats = router.stats.get(&a.key()).unwrap();
        assert_eq!(stats.requests, 2);
        assert_eq!(stats.failures, 2);
        assert!(stats.avg_latency_ms() == 5000);
        assert_eq!(ModelRouter::tier_for_kind("explore"), ModelTier::Fast);
        assert_eq!(ModelRouter::tier_for_kind("implement"), ModelTier::Standard);
        assert_eq!(ModelRouter::tier_for_kind("design"), ModelTier::Strong);
    }

    #[test]
    fn output_classification_splits_code_prose_and_tool_calls() {
        let text = "Here is the change:\n```rust\nfn main() { println!(\"hello\"); }\n```\nDone.";
        let breakdown = classify_output(text, 2, Some("toolUse"));
        assert!(breakdown.code_tokens > 0);
        assert!(breakdown.explanation_tokens > 0);
        assert_eq!(breakdown.tool_call_tokens, 160);
        assert!(breakdown.total() > 160);
        let plain = classify_output("short answer", 0, Some("stop"));
        assert_eq!(plain.tool_call_tokens, 0);
        assert!(plain.explanation_tokens > 0);
    }

    #[test]
    fn variant_scoring_prefers_correctness_over_cheap_failures() {
        let obs = vec![
            VariantObservation { variant: "cheap-fail".into(), success: false, requests: 1, input_tokens: 100, output_tokens: 10, wall_ms: 100 },
            VariantObservation { variant: "solid".into(), success: true, requests: 20, input_tokens: 5000, output_tokens: 500, wall_ms: 30_000 },
            VariantObservation { variant: "faster".into(), success: true, requests: 10, input_tokens: 2000, output_tokens: 300, wall_ms: 10_000 },
        ];
        let scores = evaluate_variants(&obs);
        assert_eq!(scores[0].variant, "faster");
        assert_eq!(scores[1].variant, "solid");
        assert_eq!(scores[2].variant, "cheap-fail");
        assert!(scores[0].score > scores[1].score);
    }
}
