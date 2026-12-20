use forge_codegraph::{CodeGraphProvider, GraphContextRequest, LocalCodeGraphProvider};
use forge_application::{default_data_dir, Forge};
use std::path::PathBuf;

const CODEGRAPH_USAGE: &str = "usage:
  forge codegraph context <symbol> [--workspace DIR] [--depth N] [--max-tokens N] [--json]
  forge codegraph impact <symbol> [--workspace DIR] [--depth N] [--json]
  forge codegraph search <query> [--workspace DIR] [--limit N] [--json]
  forge codegraph index [--workspace DIR] [--data-dir DIR]   # persist project_symbols via forge-project";

pub fn cmd_codegraph(args: Vec<String>) -> Result<i32, String> {
    let Some(sub) = args.first().map(|s| s.as_str()) else {
        println!("{CODEGRAPH_USAGE}");
        return Ok(0);
    };
    if sub == "-h" || sub == "--help" || sub == "help" {
        println!("{CODEGRAPH_USAGE}");
        return Ok(0);
    }
    let mut workspace = std::env::current_dir().map_err(|e| e.to_string())?;
    let mut data_dir = default_data_dir();
    let mut depth = 2usize;
    let mut max_tokens: Option<usize> = None;
    let mut limit = 20usize;
    let mut as_json = false;
    let mut positional = Vec::new();
    let mut iter = args[1..].iter().cloned();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--workspace" | "--cwd" => {
                workspace = PathBuf::from(iter.next().ok_or("missing value for --workspace")?)
            }
            "--data-dir" => data_dir = PathBuf::from(iter.next().ok_or("missing value for --data-dir")?),
            "--depth" => depth = iter.next().ok_or("missing value for --depth")?.parse().map_err(|_| "invalid --depth".to_string())?,
            "--max-tokens" => {
                max_tokens = Some(iter.next().ok_or("missing value for --max-tokens")?.parse().map_err(|_| "invalid --max-tokens".to_string())?)
            }
            "--limit" => limit = iter.next().ok_or("missing value for --limit")?.parse().map_err(|_| "invalid --limit".to_string())?,
            "--json" => as_json = true,
            other if other.starts_with('-') => return Err(format!("unknown codegraph option: {other}")),
            other => positional.push(other.to_string()),
        }
    }
    let root = workspace.canonicalize().map_err(|e| format!("cannot open workspace: {e}"))?;
    let provider = LocalCodeGraphProvider::new();
    match sub {
        "index" => {
            let forge = Forge::open(&data_dir).map_err(|e| e.to_string())?;
            let project = forge.projects.open_project(&root).map_err(|e| e.to_string())?;
            let report = forge_project::index_project(&root, project.id.as_str(), &forge.storage).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            } else {
                println!(
                    "indexed {} files, {} symbols across {} components (generation {})",
                    report.files_indexed, report.symbols, report.components, report.generation
                );
            }
        }
        "search" => {
            let query = positional.join(" ");
            if query.trim().is_empty() {
                return Err("codegraph search requires <query>".into());
            }
            let matches = provider.search(&root, &query, limit).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&matches).map_err(|e| e.to_string())?);
            } else if matches.is_empty() {
                println!("no symbols matched '{query}'");
            } else {
                for sym in matches {
                    println!("{}\t{}:{}:{}", sym.kind, sym.path, sym.line, sym.name);
                }
            }
        }
        "context" => {
            let symbol = positional.first().cloned().ok_or("codegraph context requires <symbol>")?;
            let context = provider
                .context(
                    &root,
                    &GraphContextRequest { symbol, include: vec![], depth, max_tokens },
                )
                .map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&context).map_err(|e| e.to_string())?);
            } else {
                println!("{} {} {}:{} (lines {}-{})", context.symbol.kind, context.symbol.name, context.symbol.path, context.symbol.line, context.symbol.line, context.symbol.end_line);
                println!("signature: {}", context.signature);
                println!("definition:\n{}", context.definition);
                if !context.related_symbols.is_empty() {
                    println!("related: {}", context.related_symbols.join(", "));
                }
                if !context.dependencies.is_empty() {
                    println!("dependencies:");
                    for dep in &context.dependencies {
                        println!("  {}:{} {}", dep.path, dep.line, dep.snippet);
                    }
                }
                if !context.consumers.is_empty() {
                    println!("consumers:");
                    for r in &context.consumers {
                        println!("  {}:{} {} — {}", r.path, r.line, r.relation, r.snippet);
                    }
                }
                if !context.tests.is_empty() {
                    println!("tests:");
                    for r in &context.tests {
                        println!("  {}:{} {}", r.path, r.line, r.snippet);
                    }
                }
                if context.truncated {
                    println!("(truncated)");
                }
            }
        }
        "impact" => {
            let symbol = positional.first().cloned().ok_or("codegraph impact requires <symbol>")?;
            let report = provider.impact(&root, &symbol, depth).map_err(|e| e.to_string())?;
            if as_json {
                println!("{}", serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?);
            } else {
                println!("impact of {} ({} {}:{})", report.symbol.name, report.symbol.kind, report.symbol.path, report.symbol.line);
                for file in &report.affected_files {
                    println!("  d={} {} — {}", file.distance, file.path, file.reason);
                }
                if !report.tests.is_empty() {
                    println!("tests: {}", report.tests.join(", "));
                }
                if report.truncated {
                    println!("(truncated)");
                }
            }
        }
        other => return Err(format!("unknown codegraph subcommand: {other}\n{CODEGRAPH_USAGE}")),
    }
    Ok(0)
}
