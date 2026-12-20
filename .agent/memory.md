# 项目记忆

由 `/remember` 和 `/retro` 自动维护，所有 agent 开工前都会读。控制在 60 条以内。
格式：`- [日期 ×验证次数] 规则。来源：…`

## 命令与环境

- [2026-12-19 ×1] 测试命令：`PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" cargo test --workspace && (cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh check)`（Rust 58 tests 通过 ~30s；nsh check ~45s）。来源：project-setup
- [2026-12-19 ×1] Rust 构建统一用缓存版 Cargo：`PATH="$HOME/.cargo/bin:$PATH"`（共享 `~/.cargo/targets`，系统 `/opt/homebrew/bin/cargo` 不走共享缓存）。来源：project-setup / README
- [2026-12-19 ×1] 跑 `forge doctor` / 任何 Pi 运行前先 `pnpm install --frozen-lockfile && pnpm build:runtime`，否则缺 `runtime/pi/dist/main.js`。来源：project-setup
- [2026-12-19 ×1] `nsh` 位于 `~/.local/bin/nsh`（0.10.1）；`nsh test` 无头测试在本机会一直挂起超时，不要把它放进测试命令；UI 校验用 `cd apps/desktop/ui && nsh check`。来源：project-setup 实测 + README
- [2026-12-19 ×1] `apps/desktop/ui` 不在根 Cargo workspace（`exclude`），不要从根 `cargo test` 期望覆盖它；它由 `nsh` 独立构建，nshm 在 `ext/ui-native`。来源：project-setup
- [2026-12-19 ×1] 测试加速：`scripts/agent-test.sh`（scope `full`/`rust`/`ui`/`runtime`，带成功缓存 + 全局锁；自动启用 `sccache`）；`AGENT_TEST_NO_LOCK=1` 可跳过锁。来源：project-setup
- [2026-12-20 ×1] 实测模型：`magpie::mistral/deepseek-v4-1-flash-1017`（`mistral/mistral-5-flash` 备选）通过 `~/.forge/ui-settings.json` 记忆为默认模型，CLI `forge run/team` 未传 `--provider/--model` 时读取该文件；免费模型易排队/限流/乱传工具参数，优先用 Mistral。来源：sanguo run11 + team1
- [2026-12-20 ×1] CLI `forge team` 的 worker 日志现在包含 started（deps/scope/resources）、工具参数摘要、usage in/out、结束 metrics（elapsed_ms/requests/max_in/total_in/total_out）；交接摘要取最后一次工具调用后的模型文本（`pick_worker_summary`）。共享工作区的 swift build/test 任务用 `heavy_build` 资源串行是预期；4 任务 sanguo team 实测约 162s、53 次请求、总输入 ~119k tokens。来源：sanguo team2 监控
- [2026-12-20 ×1] Team 任务可在 plan 指定 `"isolation": "worktree"`（CLI 与桌面 planner/submit_plan 均支持）：Forge 建 detached worktree、把主工作区未提交状态冻结为临时 base commit，成功后把变更文件拷回主工作区并移除 worktree；并行构建任务应省略 `heavy_build` 资源。来源：sanguo 克隆 worktree 实测（2 任务并行 + 最终 L2 共 79s）

## 架构与约定

- [2026-12-19 ×1] Rust 是唯一状态/策略所有者，工具调用一律经 `ToolGateway`；Pi（`runtime/pi`）只通过 NDJSON JSON-RPC over stdio 通信，只有 allowlist 工具（`read_file/list_files/search_code/write_file/edit_file/run_command/get_project_info/submit_plan/submit_result`）。来源：project-setup / docs/RUNTIME_PROTOCOL.md
- [2026-12-19 ×1] UI 与后端唯一 JSON 边界：`apps/desktop/ui/src/api.ts` → `ui-native` `ForgeApi.request(route, body)`；新增功能先在 Rust 侧加路由/服务，再在 `src/store.ts` 加 signal 与组件。来源：project-setup
- [2026-12-19 ×1] SQLite 迁移在 `migrations/NNNN_*.sql`，需在 `crates/forge-store/src/lib.rs` 的 `MIGRATIONS` 注册；只能新增不能改已有文件（当前 10 个迁移已应用）。来源：project-setup
- [2026-12-19 ×1] 代码检索用 codegraph（索引已在 `.codegraph/`：55 文件 / 1155 节点；合并或切分支后先 `codegraph sync`）。来源：project-setup

## 踩过的坑

- [2026-12-19 ×1] README 里写 `cargo test` 23/44 tests 已过时，实际当前 58 tests 全绿。来源：project-setup
- [2026-12-19 ×1] 项目没有任何 lint 配置（无 eslint/ruff/clippy 配置）；类型/编译检查即 `cargo check` + `nsh check`。来源：project-setup
- [2026-12-19 ×1] 仓库没有 `.env` / `.env.example` 或测试用本地配置文件；测试都用临时目录（`--data-dir /tmp/...`）。来源：project-setup
- [2026-12-20 ×1] Pi SDK 的 tool result `details` 只给 UI、不发给模型：模型需要看到的值（如 read_file 的 BLAKE3 `sha256`）必须拼进 content text；`runtime.ts` bridgeTool 已在正文末尾追加 `[metadata] {...}` 行。来源：sanguo dogfooding run10（模型一直传 placeholder hash）

## 用户对本项目的偏好

