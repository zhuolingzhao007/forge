use forge_application::{default_data_dir, Forge};
use forge_domain::*;
use serde_json::json;
use std::path::PathBuf;

const TEAM_USAGE: &str = "team builder commands (execution still uses: forge team --plan plan.json):
  forge team list [--all] [--data-dir DIR] [--json]
  forge team create --id ID --name NAME [--members a,b] [--coordination adaptive] OR --manifest FILE
  forge team inspect <id> [--revision N] [--data-dir DIR] [--json]
  forge team update <id> --manifest FILE [--data-dir DIR]
  forge team duplicate <id> <new-id> [--name NAME]
  forge team activate <id> <revision> | archive <id> | revisions <id>
  forge team instantiate <team-id> [--project DIR] [--conversation ID] [--data-dir DIR] [--json]
  forge team temporary --agents a,b [--name NAME] [--project DIR] [--conversation ID]
  forge team instances [--limit N] [--data-dir DIR] [--json]
  forge team add-member <instance-id> <agent> [--responsibility TEXT] [--origin user_selected|auto_selected|temporary_specialist|delegated]
  forge team remove-member <instance-id> <agent-or-instance-id> [--mode drain|transfer|cancel] [--replacement AGENT]
  forge team replace-member <instance-id> <old-agent> <new-agent> [--responsibility TEXT]
  forge team save-template <instance-id> [--id ID] [--name NAME]
  forge team post <instance-id> <key> <value...> [--kind fact|decision|contract|...] [--author ID] [--json]
  forge team board <instance-id> [--prefix PREFIX] [--limit N] [--json]
  forge team ask <instance-id> <from> <to> <question...> [--question-id ID] [--contract KEY] [--subject S] [--depth N] [--json]
  forge team answer <from> <to> <question-id> <answer...> [--evidence E]... [--json]
  forge team inbox <recipient> [--all] [--limit N] [--json]
  forge team consume <recipient> <message-id> [--json]
  forge team handoff <instance-id> <agent-or-instance-id> [--objective TEXT] [--remaining TEXT]... [--json]
  forge team recommend --require CAP[:LEVEL]... [--pinned a,b] [--excluded c] [--max-agents N] [--mode minimal|balanced|fastest] [--json]
  (use --data-dir DIR on any command)";


mod collab;
mod defs;
mod support;
pub(crate) use collab::*;
pub(crate) use defs::*;
pub(crate) use support::*;

#[cfg(test)]
#[path = "team_cli_tests.rs"]
mod tests;
