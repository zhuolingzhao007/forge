---
name: stack-rust-core
description: 本项目 Rust 核心（Cargo workspace crates、apps/cli）开发规范与配方。修改 crates/ 或 apps/cli/ 下的 Rust 代码、处理 Rust 领域任务时使用。
---

# Rust 核心开发规范（本项目）

## 技术栈与位置
- Rust edition 2021。工作区成员与共享依赖见根 `Cargo.toml`。异步用 tokio，错误用 thiserror，序列化用 serde/serde_json，哈希用 blake3。
- 代码位置：`crates/forge-*/src/lib.rs`（大模块按职责拆成同目录 `.rs`，如 `forge-tools/src/{tools_read,tools_write,tools_run,tools_context,tools_codegraph}.rs`）；CLI 入口 `apps/cli/src/main.rs` 只留 `USAGE` 与分发，子命令拆到 `run_cmd.rs` / `team_run.rs` / `agent_cli.rs` / `fabric_cli.rs` / `lab_cli.rs` 等；`apps/desktop/ui` 被根 workspace `exclude`，不在 `cargo test` 范围内
- 测试位置与写法：内联 `#[cfg(test)] mod tests` 或拆到同目录 `*_tests.rs`（大文件已拆出，如 `apps/cli/src/main_tests.rs`、`forge-tools/src/router_tests.rs`，用 `#[cfg(test)] #[path = "..."] mod tests;` 引入）；用 `assert!`/`assert_eq!`，不依赖外部服务；验证引擎/网关测试可用 `tempfile` 式临时目录或 `forge_runtime::mock::MockRuntime`

## 本项目的写法（附真实示例）
- 错误类型：每个 crate 自己定义 `thiserror::Error` 枚举（如 `crates/forge-domain/src/error.rs` 的 `ForgeError`、`crates/forge-store/src/lib.rs` 的 `StorageError`）；CLI/桥接层用 `Result<T, String>` 并 `map_err(|e| e.to_string())`
- `forge-protocol` 定义 `ToolHandler`，`forge-runtime` 和 `forge-tools` 分别依赖该契约。新工具沿 [Pi 规范](../stack-runtime/SKILL.md) 更新允许列表、网关实现、协议类型与 Pi schema。
- 桌面与 Mission 共用 `crates/forge-runtime/src/session.rs` 的会话循环。桌面租约归 `services/agent_session.rs`，Mission 的首事件超时和模型切换归 `crates/forge-mission-runner/src/runtime.rs`。回归参考同目录 `runtime_tests.rs`。
- 持久化：通过 `crates/forge-store/src/lib.rs` 的 `Storage` 方法；不要绕过它直接开连接
- 协议 / DTO：`crates/forge-protocol/src/*.rs`，serde `rename_all = "camelCase"`（如 `app.rs` 的 `CommandEnvelope`/`RunDto`）；状态枚举 `rename_all = "snake_case"`，字符串形式走 `as_str()`（参见 `crates/forge-verification/src/lib.rs` 的 `VerificationOutcome`）
- 普通 Run 通过 `crates/forge-application/src/app.rs` 的 `RunService` 创建与变更。恢复和带租约的终态提交复用 `recovery.rs` 的代次校验。Mission 命令由 `crates/forge-mission/src/service.rs` 的 `MissionService::execute` 交给 `decide.rs` 生成事件。
- 验证：`forge_verification::VerificationEngine` 选择计划（`.agent/project.toml` → Cargo/npm 回退），结果 `Passed/Failed/Blocked/Inconclusive`
- CLI 子命令：`apps/cli/src/main.rs` 里 `match` 分发，实现在各自 `*_cli.rs` / `run_cmd.rs` / `team_run.rs` 模块的 `cmd_*` 函数；新增子命令同步更新顶部 `USAGE`
- 共享存储用 `Arc<Storage>`。团队调度规则放 `crates/forge-mission/src/scheduler.rs`，执行接入 `crates/forge-mission-runner/src/runner.rs` 的 `MissionRunner`。

## 配方：在本项目里怎么做
### 新增一个 crate / 模块
1. 优先在所属 crate 下新增模块并注册 `mod`。确需独立 crate 时才在根 `Cargo.toml` 的 `members` 添加路径，复用 `[workspace.dependencies]`。
2. 对外导出放 `src/lib.rs`，错误枚举用 thiserror。
3. 在 `src/lib.rs` 末尾加 `#[cfg(test)] mod tests`（大模块用同目录 `*_tests.rs` 并 `#[path]` 引入）覆盖行为
4. 用 `scripts/agent-test.sh run rust` 或 `PATH="$HOME/.cargo/bin:$PATH" cargo test -p forge-xxx` 验证

### 新增一个 CLI 子命令
1. `apps/cli/src/main.rs` 顶部 `USAGE` 加一行
2. 分发 `match` 添分支 → 对应模块的 `cmd_xxx(args)`（新子命令建议单独新建 `xxx_cli.rs` 再 `mod` 引入，不要堆回 main.rs）
3. 需要的服务放 `forge-application` 的 `Forge` facade，不要直接塞进 main
4. 需要在测试里调用时，用 `cargo test -p forge-cli` 或直接调底层 crate 单测

### 修改运行时协议
1. 先改 `crates/forge-protocol/src/runtime.rs`（或 `rpc.rs`）
2. 同步 `runtime/pi/src/runtime.ts` / `rpc.ts` 与 `docs/RUNTIME_PROTOCOL.md`
3. 依次跑 `scripts/agent-test.sh run runtime` 和 `scripts/agent-test.sh run rust`，改动桌面调用方时补 `ui`。

## 禁忌与坑
- 不要用系统 `/opt/homebrew/bin/cargo`（不走共享缓存）；统一 `PATH="$HOME/.cargo/bin:$PATH"` 使用缓存版 cargo（共享 `~/.cargo/targets`）
- 不要改已有 `migrations/*.sql`；新迁移见 stack-database 技能
- 不要把 `apps/desktop/ui` 的代码纳入根 Cargo workspace 的测试预期；它由 `nsh` 单独构建
- 不要绕过 `ToolGateway` 的路径白名单 / `expected_hash` 冲突校验 / 写范围检查
- `run_command` 不接受 shell 字符串（program + args），超时 1–600s，环境变量白名单过滤；不要改回 shell
- 运行 `forge doctor` 之前必须先 `pnpm build:runtime` 生成 `runtime/pi/dist/main.js`

## 关键实践（该技术栈容易出错的点，≤ 8 条）
- 新增/修改 `#[serde]` 字段时同步新旧数据兼容（`#[serde(default)]`）与 camelCase 契约（`forge-protocol` 的 `deny_unknown_fields` 在 `ProposedPlan`）
- 事务性写入：状态变更 + 持久化事件要在一个 SQLite 事务里（`transition_run_with_event` / `insert_run_with_event`）
- 并发写文件用 blake3 hash 校验（`expected_hash`），`edit_file` 返回统一 diff
- 异步 trait 用 `async_trait`（见 `ApprovalGate`、`ToolHandler`）；避免在持锁期间 await
- 测试用临时目录（`std::env::temp_dir()` + 唯一名），不要写用户真实 `~/.forge`
- 日志写 stderr；stdout 在 runtime 协议里只允许 JSON-RPC 帧

## 经验规则（由 /retro 根据实际运行自动追加，每条注明日期和依据）
