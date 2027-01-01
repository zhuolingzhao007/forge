//! Attaches a frozen `policy.org` snapshot at Mission creation when the policy
//! references a `teamTemplateId`.

use serde_json::Value;
use std::sync::Arc;

pub fn with_org_snapshot(
    storage: &Arc<forge_store::Storage>,
    policy: Value,
) -> Result<Value, String> {
    let team_id = policy
        .get("teamTemplateId")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let Some(team_id) = team_id else {
        return Ok(policy);
    };
    let svc = forge_application::TeamService::new(storage.clone());
    let snapshot = svc
        .build_org_policy_snapshot(&team_id)
        .map_err(|e| e.to_string())?;
    let mut out = policy;
    let obj = out
        .as_object_mut()
        .ok_or_else(|| "mission policy must be a JSON object".to_string())?;
    obj.insert("org".to_string(), snapshot);
    Ok(out)
}
