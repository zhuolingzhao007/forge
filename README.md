<p align="center"><img src="apps/desktop/ui/icon.png" width="84" alt=""></p>
<h1 align="center">Forge</h1>

<p align="center">
  <strong>A local-first coding agent for macOS</strong><br>
  <a href="README.zh-CN.md">简体中文</a> · <a href="#build--test">Quick start</a> · <a href="#architecture">Architecture</a> · <a href="LICENSE">MIT license</a>
</p>

Open a repository, ask a question about the code, or give Forge a change to implement. Follow each tool call, review the diff, and see which checks ran in the same desktop window. For larger changes, split the work into a **Mission** with parallel tasks and a review step.

![Forge showing a search race fix, two modified files, acceptance criteria and a passing test run in a sample project](.github/assets/forge-workbench.png)

*The NSH desktop app with sample data. The interface is in Chinese. The steps below use the labels shown in the app.*

## Build & test

### Run from source

On macOS, install [stable Rust](https://rustup.rs/), [Node.js 24](https://nodejs.org/) and [pnpm 10](https://pnpm.io/installation). If you need [NSH](https://nsh.dev/), install the version used in CI and follow the installer’s `PATH` instructions.

```sh
curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.10.1 sh
```

If you already use Forge, close older instances before opening the same data directory. [Migration 0034](migrations/0034_mission_leases.sql) marks previously running Missions for recovery. [Migration 0035](migrations/0035_mission_merges.sql) adds a journal for pending workspace merges.

```sh
git clone https://github.com/zhuolingzhao007/forge.git
cd forge
pnpm install --frozen-lockfile
pnpm build:runtime
cd apps/desktop/ui
nsh run .
```

### Try a read-only task

1. **Open the Forge repository.** Choose **打开项目** during setup, or **选择项目 → 选择文件夹…** under the message box. Select the cloned `forge` folder.
2. **Connect a model.** Go to **设置 → 模型 → 新增供应商**. Enter the provider ID, base URL, API type, API key and one model ID per line. Choose **保存供应商**, then select a default model. Use **从 Pi 导入** to import an existing Pi configuration.
3. **Set the current chat to read-only.** Select **审批 → 只读模式** under the message box. This blocks file writes and commands. Try this prompt in **对话**.

   > Use only file reads and search. Trace a chat message from the Send button through `/run` to the Rust service that starts the run. List the files and functions in order.

Follow the answer from [`startTurn`](apps/desktop/ui/src/state/chat.ts) through [`start_run`](apps/desktop/ui/ext/ui-native/src/handlers.rs) to [`PreparedTurn::start`](crates/forge-application/src/execution.rs).

**Permissions.** The initial policy allows project writes and command execution automatically. Select **每次写入前询问** for approval prompts in the current chat. Set the default for new chats in **设置 → 权限与安全**.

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

`nsh test` covers the Rust bridge, TypeScript units and headless UI. Live model tests are opt-in. See the [desktop test guide](apps/desktop/ui/README.md) and [CI workflow](.github/workflows/ci.yml).

</details>

## Using Forge

| In the app | What you can do |
| --- | --- |
| **对话** · Chat | Mention files or symbols with `@`, inspect tool calls and review edits by hunk. |
| **团队** · Missions | Review a plan, adjust it with feedback and run independent tasks in parallel. The default `slot` mode isolates concurrent writing tasks and checks for conflicts before merging. `shared` works directly in the project. |
| **工程** · Engineering | Explore callers in **代码图**, run project checks in **验证** and inspect changes in **Git**. |
| **设置** · Settings | Add skills and stdio MCP servers, inspect project memory, or enable Context Mode under **上下文与索引** to search large tool outputs locally. |

### Resuming an interrupted merge

Before copying changes from a slot, Forge saves the verified files and records their original and target versions. After an interruption, L0 and L1 Missions wait for **继续**. L2 and higher resume automatically when the journal is available. Forge skips files that already match the target and applies only the remaining changes.

If a file matches neither version, the Mission pauses. Save your edits elsewhere, restore the file to its original or target version, then choose **继续**. Choose **停止** to discard the pending merge and keep the files already written. An interrupted submission from an older version can also pause for manual inspection.

### Data and model access

Forge stores history and run state in `~/.forge/forge.db`. Provider settings live in `~/.forge/pi/models.json` and credentials in `~/.forge/pi/auth.json`. Set `FORGE_DATA_DIR` before launch to use another directory. Model requests send the prompt and relevant context, which can include source code and tool output, to the provider you select.

### Running a packaged build

Keep `Forge.app`, `runtime/pi` and `resources` together when extracting the desktop ZIP. Node.js must be available on `PATH`. To move either directory, set `FORGE_RUNTIME_DIR` or `FORGE_RESOURCES_DIR`. The [packaging workflow](.github/workflows/package.yml) builds the ZIP on manual runs and publishes it to GitHub Releases for `v*` tags.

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
