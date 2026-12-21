# 项目说明（给 agent 看的）

## 项目记忆（自动维护，勿删此行）
@.agent/memory.md
@.agent/glossary.md

## 这是什么
Forge：local-first 软件工程 agent 平台，由 NSH 桌面工作台（TSX + Rust 原生桥）、CLI、Rust 核心（工具网关 / 验证 / SQLite 持久化 / 调度）和 Pi Node 子进程运行时组成。

## 技术栈
- 语言 / 框架：Rust（Cargo workspace，edition 2021，21 个 `forge-*` crate + `apps/cli`）、NSH 0.10.1（TSX 前端 + nshm Rust 原生模块）、Node.js/TypeScript（`runtime/pi`，Pi SDK 0.73.1）
- 数据库：SQLite（`rusqlite` bundled；迁移 SQL 在 `migrations/`，由 `crates/forge-store/src/lib.rs` 嵌入注册）
- 包管理器：Rust → cargo（优先 `~/.cargo/bin/cargo` 缓存版）；Node → pnpm（workspace：`runtime/*`、`apps/*`）

## 常用命令
- 安装依赖：`pnpm install --frozen-lockfile && pnpm build:runtime`（Rust 依赖由 cargo 自动下载）
- 构建：`PATH="$HOME/.cargo/bin:$PATH" cargo build`；运行时 `pnpm build:runtime`
- 运行全部测试：`PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" cargo test --workspace && (cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh check)`  ← 同时写进 .claude/test-command
- 类型检查 / lint：`PATH="$HOME/.cargo/bin:$PATH" cargo check`；UI 用 `cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh check`（项目没有独立 lint 配置）
- 测试加速：`scripts/agent-test.sh list`（scope：`full` / `rust` / `ui` / `runtime`）；`scripts/agent-test.sh affected <base>`；二次运行命中成功缓存
- 代码检索：`codegraph explore/query/node/affected`（索引在 `.codegraph/`；合并或切分支后先 `codegraph sync`，缺失时 `codegraph init`）

## 如何实际验证（verifier 真实运行时使用）
- 项目类型：桌面应用（macOS NSH host）+ CLI + Rust 库；无 HTTP 服务 / 无浏览器自动化
- CLI 冒烟：
  - `./target/debug/forge doctor --data-dir /tmp/forge-check` → 输出 database migrations / node / pi runtime 三行 `ok`
  - `./target/debug/forge snapshot --data-dir /tmp/forge-check --json` → 输出 `{"projects":[],"runs":[],"sequence":0}`
  - 注意：需先 `pnpm build:runtime` 生成 `runtime/pi/dist/main.js`
- 桌面 UI 启动：`cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
  - 代码更新不需要重启宿主：`--auto-reload` 会在宿主运行时原地重建 Rust/TSX（日志：`the app's Rust code changed: building it while the app runs`），窗口不会关闭。`scripts/restart-ui.sh` 在已有 dev host 时只触发原地重建，没有宿主时才用 launchd 后台拉起；不要为更新代码去 kill `nsh run` / `launchctl remove` 当前宿主（会连带杀掉 app 内的 agent，重启步骤也可能执行不到）。只有宿主卡死时才用 `scripts/restart-ui.sh --force`。
  - 该环境已验证可启动并连接；无 HTTP 健康检查地址
- UI 类型检查：`cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh check`（已验证）
- 已知不可用：`nsh test` 无头测试运行器在本机会一直挂起超时（README 已记录，`apps/desktop/ui/App.test.tsx` 因此未纳入 test-command）

## 目录结构
```
apps/cli/                  CLI 入口（forge run/team/verify/snapshot/doctor/...）
apps/desktop/ui/           NSH 0.10.1 桌面应用（App.tsx + src/ TSX 组件 + src/store.ts 状态）
  ext/ui-native/           应用自带 nshm Rust 原生模块（ForgeApi 路由，单 JSON 边界）
crates/                    21 个 Rust crate：domain/protocol/store/runtime/tools/workspace/
                           verification/context/knowledge/project/execution/application/
                           evaluation/observability/provider-sdk/host/nsh/environment/
                           intelligence/artifacts/codegraph
migrations/                SQLite 迁移 SQL（0001..0022，只新增不改旧文件）
resources/skills/          Forge 内置技能（explore-codebase / implement-feature / review-changes）
runtime/pi/                Pi Node 子进程（@forge/pi-runtime，TS 编译到 dist/）
docs/                      架构、NSH UI 契约、运行时协议、UI 规格、ADR
design/prototype.html      UI 原型
```
- 测试位置：Rust 单元测试内联在各 crate 的 `src/*.rs` 的 `#[cfg(test)] mod tests`；UI 测试在 `apps/desktop/ui/App.test.tsx`（nsh/test）
- 验收测试目录：暂无 `tests/acceptance/`

## 架构约定
- 模块边界：Rust 是唯一状态与策略所有者；所有工具调用经 `ToolGateway`（`crates/forge-tools/src/lib.rs`）；Pi 只通过 NDJSON JSON-RPC 2.0 over stdio 与 Rust 通信（协议见 `docs/RUNTIME_PROTOCOL.md`）；写工具带 blake3 `expected_hash` 冲突保护
- UI 边界：TSX 只通过 `apps/desktop/ui/src/api.ts` 的 `api(route, body)` 调 `ui-native` 的 `ForgeApi.request`，所有执行与持久化留在 Rust；数据目录 `$FORGE_DATA_DIR`（默认 `~/.forge`）
- 错误处理：库层用 `thiserror` 枚举（如 `ForgeError`、`StorageError`）；CLI / nshm 桥边界返回 `Result<_, String>` 并映射为 JSON 错误
- 序列化：协议 / DTO 用 serde，`camelCase`（如 `CommandEnvelope`、`RunDto`），枚举 `rename_all` 小写
- 命名：Rust crate `forge-*` / 模块 snake_case；TSX 组件 PascalCase（`src/components/*.tsx`），状态集中在 `src/store.ts` 的 `createAppState()` signal
- 数据库迁移：新增 `migrations/NNNN_*.sql`，在 `crates/forge-store/src/lib.rs` 的 `MIGRATIONS` 注册（用 `include_str!`）
- Rust 构建：统一把 `~/.cargo/bin` 放到 PATH 前，使用缓存版 cargo（共享 `~/.cargo/targets`）；`apps/desktop/ui` 不在根 Cargo workspace（`exclude`），由 `nsh` 构建，其 Rust 在 `ext/ui-native`
- 测试写法：Rust 行为测试内联在对应模块 `#[cfg(test)]`，使用 `assert!` / `assert_eq!`，不依赖外部服务

## 禁区（不要碰）
- `migrations/` 已有文件只能新增不能改；不得删除或重排 migration 列表
- 不要绕过 `ToolGateway`、路径规范化/白名单、blake3 hash 冲突保护（`crates/forge-tools/src/lib.rs`、`crates/forge-runtime`）
- 不要禁用 Pi 的 allowlist / 空 ResourceLoader（`runtime/pi/src/runtime.ts`）
- `.nsh/`、`target/`、`dist/`、`node_modules/` 为生成物，不要手改
- 不要提交真实密钥或 `.env`；`--token` 等只用于测试

## 需要人工审核的改动
- 数据库迁移（`migrations/` + `forge-store`）
- 工具网关策略 / 审批（`forge-tools`）、运行时协议 wire 变更（`forge-protocol`、`docs/RUNTIME_PROTOCOL.md`）
- `forge-host` 的 token 鉴权
- 删除数据的逻辑（storage gc、recovery 对编辑日志的判定）
