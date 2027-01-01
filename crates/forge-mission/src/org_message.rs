use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectedNote {
    pub from_slot: Option<String>,
    pub to_slot: String,
    pub text: String,
    pub ts: i64,
}

pub fn handle(
    _state: Option<&crate::state::MissionState>,
    _cmd: &crate::decide::Command,
) -> Result<Vec<crate::events::MissionEvent>, String> {
    Ok(Vec::new())
}

pub fn notes_block_for_slot(_state: &crate::state::MissionState, _slot_id: &str) -> String {
    String::new()
}
