mod actions_cli;
mod agent_cli;
mod codegraph_cli;
mod conversation_cli;
mod evolution_cli;
mod fabric_cli;
mod fabric_layer_cli;
mod foundation_cli;
mod lab_cli;
mod self_boot;
mod team_cli;

pub(crate) const USAGE: &str = "usage:
  forge [run] [options] <prompt>      run the coding agent
  forge agent list|create|inspect|update|duplicate|activate|archive|revisions|run ...
  forge conversation create|list|show|send ...
  forge attachment import <path>
  forge team list|create|inspect|instantiate|temporary|instances|add-member|remove-member|replace-member|save-template|recommend ...
  forge codegraph context|impact|search|index ...
  forge fabric capture|snapshots|show|diff|read|verify|staging-clean|gc ...
  forge manifest show <run-id>|list
  forge observations collect <run-id>|analyze <run-id>|list
  forge evaluate fixture <fixture-dir> --workspace DIR | prepare <fixture-dir> <dir> | compare <samples.json> ...
  forge evolution scan|auto|draft-inputs|effectiveness|opportunities|proposal|propose-agent|propose-team|propose-knowledge|propose-skill|propose-config|proposals|experiment|experiments|promote|rollback|active|active-config|promotions ...
  forge actions plan|run --workspace DIR | impact --workspace DIR --changed a,b
  forge lab candidate create|write|materialize|build|show | bundle create | promote | rollback | active | harness ...
  forge team --plan plan.json [options]
  forge verify [options]
  forge runs [--workspace DIR] [--limit N]
  forge snapshot [--workspace DIR] --json
  forge knowledge add|list ...
  forge experience list|approve|reject ...
  forge retro <run-id>
  forge evolve <run-id>       # complete self-evolution cycle: retro + feedback + promotion
  forge audit [--workspace DIR] [--deep]
  forge skills list | forge skills evaluate <observations.json>
  forge recover [--data-dir DIR] [--mark-paused] [--workspace DIR] [--resume RUN_ID]
  forge benchmark --fixture DIR [--variant ID] [--data-dir DIR]
  forge inspect <run-id> [--data-dir DIR]    # metrics/span report
  forge run profile|critical-path|waste|tools|timeline <run-id> [--data-dir DIR] [--json]
  forge run compare <baseline-run> <candidate-run> [--data-dir DIR] [--json]
  forge doctor [--data-dir DIR] [--runtime-dir DIR]
  forge mission create --workspace DIR objective | list | handoff <id> [--run ID --completed TEXT --remaining TEXT] | resume <id>
  forge storage inspect | gc [--data-dir DIR] [--dry-run]
  forge project index|inspect|symbols <query> [--workspace DIR] [--data-dir DIR]
  forge providers list [--workspace DIR]
  forge serve [--listen 127.0.0.1:7878] --token TOKEN [--data-dir DIR]
  forge --help

run options:
  --workspace DIR        project root (default: cwd)
  --provider P --model M model override (default: remembered UI model from ui-settings.json, else first available Pi model)
  --read-only            deny write/edit/command tools
  --ask                  ask for approval before every write/edit/command
  --context-mode         keep large output out of context: expose ctx_* tools, index big output locally
  --worktree             run in a fresh detached git worktree (kept after run)
  --verify LEVEL         run verification after agent completion (L1..L5)
  --resume SESSION_ID    resume a persisted Pi session
  --resume-run RUN_ID    resume an interrupted run from its persisted checkpoint/lease
  --mission MISSION_ID   inject mission handoff context and auto-record handoff
  --agent ID             use a registered agent's instructions, model policy, skills and tools
  --conversation ID      attach the run to a persisted conversation (history, images, new messages)
  --system-prompt TEXT   override system prompt

team options:
  --plan FILE            JSON plan: {tasks:[{id,objective,depends_on,write_scope,resources,kind,isolation:shared|worktree,agent:<id>}]}
  --team TEAM_ID         instantiate this team template and assign tasks to its member agents
  --team-instance ID     reuse an existing team instance (mutually exclusive with --team)
  --max-agents N         max concurrent task sessions (default 2)
  --mission MISSION_ID   auto-record handoff for failed/pending tasks
  --verify-nodes LEVEL   add per-task Verification DAG nodes (L1..L5)
  --resume-run RUN_ID    resume an interrupted team run (skips succeeded tasks)
  --resource KEY=CAP     resource capacity (repeatable; defaults: heavy_build=1, light_tests=4, llm_sessions=4, worktrees=3)
  plus --workspace/--data-dir/--runtime-dir/--provider/--model/--read-only/--ask/--context-mode/--verify

verify options:
  --workspace DIR | --level L1..L5 | --changed PATH (repeatable) | --no-cache";

mod cli_support;
mod misc_cli;
mod run_cmd;
mod team_run;

use misc_cli::*;
use run_cmd::*;
use team_run::*;

#[tokio::main]
async fn main() {
    self_boot::maybe_reexec_active_bundle();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(|s| s.as_str()) {
        Some("-h") | Some("--help") | None => {
            println!("{USAGE}");
            Ok(0)
        }
        Some("verify") => cmd_verify(args[1..].to_vec()).await,
        Some("runs") => cmd_runs(args[1..].to_vec()),
        Some("snapshot") => cmd_snapshot(args[1..].to_vec()),
        Some("knowledge") => cmd_knowledge(args[1..].to_vec()),
        Some("experience") => cmd_experience(args[1..].to_vec()),
        Some("retro") => cmd_retro(args[1..].to_vec()),
        Some("evolve") => cmd_evolve(args[1..].to_vec()),
        Some("audit") => cmd_audit(args[1..].to_vec()),
        Some("skills") => cmd_skills(args[1..].to_vec()),
        Some("recover") => cmd_recover(args[1..].to_vec()).await,
        Some("benchmark") => cmd_benchmark(args[1..].to_vec()).await,
        Some("inspect") => cmd_inspect(args[1..].to_vec()),
        Some("doctor") => cmd_doctor(args[1..].to_vec()).await,
        Some("mission") => cmd_mission(args[1..].to_vec()),
        Some("storage") => cmd_storage(args[1..].to_vec()),
        Some("project") => cmd_project(args[1..].to_vec()),
        Some("providers") => cmd_providers(args[1..].to_vec()),
        Some("serve") => cmd_serve(args[1..].to_vec()).await,
        Some("agent") => agent_cli::cmd_agent(args[1..].to_vec()).await,
        Some("conversation") | Some("conv") => {
            conversation_cli::cmd_conversation(args[1..].to_vec())
        }
        Some("attachment") | Some("attachments") => {
            conversation_cli::cmd_attachment(args[1..].to_vec())
        }
        Some("codegraph") => codegraph_cli::cmd_codegraph(args[1..].to_vec()),
        Some("fabric") => fabric_cli::cmd_fabric(args[1..].to_vec()),
        Some("manifest") => foundation_cli::cmd_manifest(args[1..].to_vec()),
        Some("observations") => foundation_cli::cmd_observations(args[1..].to_vec()),
        Some("evaluate") => foundation_cli::cmd_evaluate(args[1..].to_vec()).await,
        Some("evolution") => evolution_cli::cmd_evolution(args[1..].to_vec()),
        Some("actions") => actions_cli::cmd_actions(args[1..].to_vec()).await,
        Some("lab") => lab_cli::cmd_lab(args[1..].to_vec()).await,
        Some("team") => {
            let rest = args[1..].to_vec();
            if team_cli::is_builder_invocation(&rest) {
                team_cli::cmd_team_builder(rest)
            } else {
                cmd_team(rest).await
            }
        }
        Some("run") => {
            let rest = args[1..].to_vec();
            if is_run_analytics_invocation(&rest) {
                cmd_run_analytics(rest)
            } else {
                cmd_run(rest).await
            }
        }
        _ => cmd_run(args).await,
    };
    let code = match code {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err}");
            1
        }
    };
    if code != 0 {
        std::process::exit(code);
    }
}
#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
