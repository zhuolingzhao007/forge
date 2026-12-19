use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GateDecision {
    Pass,
    RequiresApproval,
    Inconclusive,
    Revise,
    Blocked,
}

/// Aggregate gate results. Every required gate must have a result: an empty
/// result set can never auto-pass when gates are required.
pub fn aggregate_gates(
    required: &[String],
    results: &HashMap<String, GateDecision>,
) -> Result<GateDecision, String> {
    let missing: Vec<&String> = required.iter().filter(|gate| !results.contains_key(*gate)).collect();
    if !missing.is_empty() {
        return Err(format!("missing required gate results: {:?}", missing));
    }
    let all: Vec<GateDecision> = if required.is_empty() {
        results.values().copied().collect()
    } else {
        required.iter().filter_map(|gate| results.get(gate).copied()).collect()
    };
    if all.contains(&GateDecision::Blocked) {
        return Ok(GateDecision::Blocked);
    }
    if all.contains(&GateDecision::Revise) {
        return Ok(GateDecision::Revise);
    }
    if all.contains(&GateDecision::Inconclusive) {
        return Ok(GateDecision::Inconclusive);
    }
    if all.contains(&GateDecision::RequiresApproval) {
        return Ok(GateDecision::RequiresApproval);
    }
    Ok(GateDecision::Pass)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_gate_fails_and_precedence_holds() {
        let empty = HashMap::new();
        assert!(aggregate_gates(&["verification".into()], &empty).is_err());
        let mut results = HashMap::new();
        results.insert("verification".into(), GateDecision::Pass);
        results.insert("review".into(), GateDecision::RequiresApproval);
        results.insert("contract".into(), GateDecision::Revise);
        assert_eq!(aggregate_gates(&["verification".into(), "review".into(), "contract".into()], &results).unwrap(), GateDecision::Revise);
        assert_eq!(aggregate_gates(&["verification".into(), "review".into()], &results).unwrap(), GateDecision::RequiresApproval);
        assert_eq!(aggregate_gates(&["verification".into()], &results).unwrap(), GateDecision::Pass);
    }
}
