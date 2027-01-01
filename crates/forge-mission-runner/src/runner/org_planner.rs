//! Org slot roster section appended to the Mission planner prompt.

use serde_json::Value;

/// Render the slot roster instructions for org-bound missions, or `""` when the
/// mission policy has no non-empty `org.slots` snapshot (non-org prompts unchanged).
pub(crate) fn roster_prompt_section(policy: &Value) -> String {
    let Some(slots) = policy
        .get("org")
        .and_then(|org| org.get("slots"))
        .and_then(Value::as_array)
        .filter(|slots| !slots.is_empty())
    else {
        return String::new();
    };

    let mut out = String::from(
        "\n\n[Org slot roster]\n\
         This mission belongs to a team organization. Each task object you emit MUST include a \
         \"slotId\" field set to one of the slotId values in the roster below (never invent slot ids). \
         You MAY also include \"agentId\" matching the chosen slot's agentId; omit \"agentId\" when \
         the slot should resolve its own role.\nRoster (slotId | agentId | maxSwarm | responsibility):\n",
    );
    for slot in slots {
        let slot_id = slot.get("slotId").and_then(Value::as_str).unwrap_or("");
        let agent_id = slot.get("agentId").and_then(Value::as_str).unwrap_or("");
        let max_swarm = slot.get("maxSwarm").and_then(Value::as_u64).unwrap_or(1);
        let responsibility = slot
            .get("responsibility")
            .and_then(Value::as_str)
            .unwrap_or("");
        out.push_str(&format!(
            "- slotId: {slot_id} | agentId: {agent_id} | maxSwarm: {max_swarm} | responsibility: {responsibility}\n"
        ));
    }
    out.push_str(
        "Assign each task to the slot whose responsibility best matches the task; tasks assigned to a \
         slot share that slot's maxSwarm concurrency limit.\n",
    );
    out
}
