<p align="center"><img src="apps/desktop/ui/icon.png" width="84" alt=""></p>
<h1 align="center">Forge</h1>

<p align="center">
  <strong>A local-first coding agent for macOS</strong><br>
  <a href="README.zh-CN.md">简体中文</a> · <a href="#build--test">Quick start</a> · <a href="#architecture">Architecture</a> · <a href="LICENSE">MIT license</a>
</p>

Open a repository, ask a question about the code, or give Forge a change to implement. Follow each tool call, review the diff, and see which checks ran in the same desktop window. For larger changes, split the work into a **Mission** with parallel tasks and a review step.

<table>
  <tr>
    <th width="50%">Chinese interface (default)</th>
    <th width="50%">English interface</th>
  </tr>
  <tr>
    <td><img src=".github/assets/forge-workbench-zh.png" alt="Forge workbench in the default Chinese interface with sample data"></td>
    <td><img src=".github/assets/forge-workbench-en.png" alt="Forge workbench in the English interface with the same sample data"></td>
  </tr>
</table>

*Sample data. Both screenshots show the same sample project with the unified Burgundy Wine brand color (`#8C2B56`); only the interface language differs. To switch, see [Interface language](#interface-language).*

## Build & test

### Run from source

On macOS, install [stable Rust](https://rustup.rs/), [Node.js 24](https://nodejs.org/) and [pnpm 10](https://pnpm.io/installation). If you need [NSH](https://nsh.dev/), install the version used in CI and follow the installer’s `PATH` instructions.

```sh
curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.12.0 sh
```

Close older instances before reopening the same data directory. Forge upgrades the database on startup. [0034](migrations/0034_mission_leases.sql) marks running Missions for recovery, [0035](migrations/0035_mission_merges.sql) journals pending merges, [0036](migrations/0036_project_workspaces.sql) adds workspace identity and index publication tracking, and [0037](migrations/0037_run_missions.sql) links delegated executions to their conversation turns. Forge records the identity of an existing project on its first successful directory check.

```sh
git clone https://github.com/zhuolingzhao007/forge.git
cd forge
pnpm install --frozen-lockfile
pnpm build:runtime
cd apps/desktop/ui
nsh run .
```

### Try a read-only task

1. **Open the Forge repository.** Choose **Open project** during setup, or **Select project → Choose folder…** under the message box. Select the cloned `forge` folder.
2. **Connect a model.** Go to **Settings → Model → Add provider**. Enter the provider ID, base URL, API type, API key and one model ID per line. Choose **Save provider**, then select a default model. Use **Import from Pi** to import an existing Pi configuration.
3. **Set the current chat to read-only.** Select **Approval → Read-only** under the message box. This blocks file writes and commands. Try this prompt in **Chat**.

   > Use only file reads and search. Trace a chat message from the Send button through `/run` to the Rust service that starts the run. List the files and functions in order.

Follow the answer from [`startTurn`](apps/desktop/ui/src/state/chat.ts) through [`start_run`](apps/desktop/ui/ext/ui-native/src/handlers.rs) to [`PreparedTurn::start`](crates/forge-application/src/execution.rs).

**Permissions.** The initial policy allows project writes and command execution automatically. Select **Ask before each write** for approval prompts in the current chat. Set the default for new chats in **Settings → Permissions & Security**.

### Work with a team in the same task

Choose **Auto**, **Single agent**, or **Multi-agent** above the message box. Auto delegates an approved plan when it contains independent implementation tasks with bounded, non-overlapping write scopes and the concurrency limit allows parallel work. Single agent keeps execution in the primary session. Multi-agent runs the selected workflow and returns its result to that session.

The conversation shows collaboration progress and approvals in place. Send immediate corrections to the active workers or queue a follow-up for the primary agent. Subsequent questions use the original thread and the previous execution result. Existing standalone team tasks remain accessible from recent tasks and task history.

<details>
<summary>Run the test suites</summary>

After building the runtime, start in the repository root. Run one NSH command at a time.

```sh
cargo test --workspace --locked
pnpm --filter @forge/pi-runtime test
cd apps/desktop/ui
nsh check
nsh test
```

`nsh test` covers the Rust bridge, TypeScript units and headless UI. Live model tests are opt-in. See the [offline project checks](apps/desktop/ui/README.md#offline-project-checks) and [CI workflow](.github/workflows/ci.yml).

</details>

See [Contributing](CONTRIBUTING.md) for feature branches, pull requests and the required CI gate before merging.

## Using Forge

| In the app | What you can do |
| --- | --- |
| **Chat** | Mention files or symbols with `@`, inspect tool calls and review edits by hunk. |
| **Team** | Review a plan, adjust it with feedback and run independent tasks in parallel. With [LayerFS](https://layerfs.ai) installed, each writing task runs on its own branch and is verified and checked for conflicts before merging. Without it, tasks write the project directory directly, with no isolation. |
| **Engineering** | Explore callers in **Code Graph** and inspect changes in **Git**. |
| **Settings** | Add skills and stdio MCP servers, inspect project memory, or enable Context Mode under **Context & Index** to search large tool outputs locally. |

### Interface language

Forge defaults to Chinese and also includes an English interface. Open **Settings** from the bottom of the left sidebar, the gear icon in the top-right bar, or **Cmd + ,**. Under **General**, find **Input & Interface → Interface language** and choose **English** or **简体中文**.

The change applies immediately and is saved as `"language": "en"` or `"zh"` in `~/.forge/ui-settings.json`, so it survives restarts. Buttons, labels, dialogs and status notices switch language; model responses, code and backend log text stay in their original language. Switching back to **简体中文** restores the Chinese labels shown in the screenshot above.

### Project initialization

Open a folder, select a recent project or return to an earlier chat. Forge checks the workspace, reads project rules and starts indexing locally. You can send the first message while it works. Click the project name below the message box and choose **Project Setup**, or use the card in a new chat. For an empty folder, **Describe the project to create** starts a draft. On the home view the right-side details panel starts collapsed; click the panel toggle in the top-right bar to open Project Directory when you need it.

| Goal | In the app |
| --- | --- |
| Recover a moved project | Choose **Relocate** and select the original directory. If another repository occupies the old path, confirm **Open as New Project** to give it separate history and knowledge. |
| Check a module | Select a directory in **Project Structure**. **Dev Environment** shows commands, sources, working directories and missing tools. **Available** means the program is available. Click **运行验证** there to run and see inline results, or re-run checks on a chat turn's verification card. |
| Find a definition | **Code Graph** shows coverage, skipped files and the published revision. Pause, resume or rebuild there. Choose a definition by path and line in search or with `@`. The built-in graph updates changed files and infers references from source text. |
| Inspect task context | **Settings → Project Memory → Last Context Injection** lists items included or dropped under the context budget. Mission workers query and verify their own workspace. Incomplete change mappings expand verification to all declared test targets. |
| Use an external graph | Put `@colbymchenry/codegraph` CLI 1.6.7 on `PATH` and choose **Code Graph → External CodeGraph**. Choose **Initialize** to create `.codegraph/` in this folder. Forge syncs an existing local index and falls back to the built-in graph when unavailable. |

Choose **Project Structure → AI Analysis** to request an architecture review. This sends the overview, rule previews, README excerpts and symbol locations to your selected model. Edit the draft, then choose **Save to Project Knowledge** for later tasks or preview an append to `AGENTS.md`. Edit `.agent/project.toml` in **Dev Environment**. Both file edits require a diff preview and **Confirm Write to …**. If the file changes, preview it again.

### Resuming an interrupted merge

Before copying changes from a slot, Forge saves the verified files and records their original and target versions. After an interruption, L0 and L1 Missions wait for **Continue**. L2 and higher resume automatically when the journal is available. Forge skips files that already match the target and applies only the remaining changes.

If a file matches neither version, the Mission pauses. Save your edits elsewhere, restore the file to its original or target version, then choose **Continue**. Choose **Stop** to discard the pending merge and keep the files already written. An interrupted submission from an older version can also pause for manual inspection.

### Data and model access

The default data directory is `~/.forge/`. It contains history and run state in `forge.db`, provider settings in `pi/models.json`, credentials in `pi/auth.json` and UI preferences (theme, interface language, shortcuts) in `ui-settings.json`. Each `projects/<projectId>/` holds preferences and, for the built-in graph, a rebuildable `graph.db` with paths, hashes, identifiers and symbol signatures. Clearing the Context Mode index removes cached tool output and file text for this project.

To try Forge with temporary app data, run `FORGE_DATA_DIR="$(mktemp -d)" nsh run .` from `apps/desktop/ui`. File edits and external indexing still target the selected folder. Forge sends your prompt and relevant context to the selected model provider. This can include source code, project knowledge and tool output.

### Running a packaged build

Download `forge-desktop-<version>-macos-arm64.zip` from [GitHub Releases](https://github.com/zhuolingzhao007/forge/releases). It contains a single self-contained `Forge.app` (with the production Pi runtime and `resources/` inside `Contents/Resources/`), so you can move `Forge.app` to `/Applications` by itself after unzipping.

Requirements and first launch:

- macOS 14+ on Apple Silicon (arm64) and Node.js in a standard location (`/opt/homebrew/bin/node`, `/usr/local/bin/node`, mise/volta/asdf, or `PATH`; Node 24 recommended).
- CI packages are ad-hoc signed with no Apple certificate and are not notarized. On first launch right-click `Forge.app` → **Open**, or run `xattr -dr com.apple.quarantine Forge.app`.
- Verify integrity next to the download with `shasum -a 256 -c forge-desktop-<version>-macos-arm64.zip.sha256`.
- LayerFS is optional: without `layerfs` available, write attempts run directly in the project directory without slot isolation.

To publish a release from GitHub Actions (`.github/workflows/ci.yml`), bump `[workspace.package] version` in `Cargo.toml`, merge to `master`, then push the matching tag:

```bash
git tag v0.1.0
git push origin v0.1.0
```

Tag pushes `v*` run the full test matrix (`CI gate`) and build the macOS package in parallel (ad-hoc signed, signature-verified, and smoke-tested to confirm the app starts its bundled Pi runtime). The `release` job publishes the GitHub Release only after both succeed; a tag that does not match `Cargo.toml` fails the version check immediately. To test packaging without creating a release, run **Actions → CI → Run workflow** on `master` with **package_macos** checked and download the `forge-desktop-macos` artifact.

## Architecture

The NSH desktop manages interaction and selection. Rust owns execution, permissions and durable state. A Node.js child process runs the Pi model loop. Chat and Missions have separate lifecycles and share the tool gateway and session runner.

| Start here | Responsibility |
| --- | --- |
| [NSH state](apps/desktop/ui/src/state) → [API](apps/desktop/ui/src/api.ts) → [Rust bridge](apps/desktop/ui/ext/ui-native/src/lib.rs) | Typed requests and test doubles share a [route map](apps/desktop/ui/README.md#route-contracts). A change notification wakes incremental reads. The UI reconciles across instances and discards stale replies. |
| [Chat execution](crates/forge-application/src/execution.rs) | `PreparedTurn` starts a run with its thread, events and recovery state in one transaction. `RunExecution` persists the final transcript and status before reporting completion. |
| [Mission scheduler](crates/forge-mission) → [runner](crates/forge-mission-runner) | Schedule tasks and review changes. The [merge runner](crates/forge-mission-runner/src/runner/merge.rs) checks the lease and attempt before applying a journaled batch and accepting it. |
| [Runtime session](crates/forge-runtime/src/session.rs) ↔ [Pi adapter](runtime/pi/src/runtime.ts) | `run_prompt_turn` exchanges newline-delimited JSON with Pi and routes events by session and invocation. |
| [Tools](crates/forge-tools) · [Storage](crates/forge-store) · [Migrations](migrations) | Enforce approval, write scope and file hash checks. Persist state changes alongside their events in SQLite. |

## License

Forge is available under the [MIT License](LICENSE). Third-party notices cover the [file icons](resources/file-icons/LICENSE) and [pstack-derived skills](resources/skills/LICENSE-pstack.txt).
