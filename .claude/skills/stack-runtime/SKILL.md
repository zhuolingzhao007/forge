---
name: stack-runtime
description: 本项目 Pi Node 运行时（runtime/pi，@forge/pi-runtime）开发规范与配方。修改 runtime/pi 下 TypeScript 代码或
  NDJSON 协议实现时使用。
---

# Pi 运行时开发规范（本项目）

## 技术栈与位置
- 框架 / 版本：TypeScript 5.9（`tsc -p tsconfig.json` 输出到 `dist/`），包 `@forge/pi-runtime`（私有），`@mariozechner/pi-coding-agent 0.73.1`、`typebox 1.4.10`、Node 24
- 代码位置：`runtime/pi/src/main.ts`（入口，监听 stdio）、`src/rpc.ts`（`RpcPeer` NDJSON JSON-RPC 2.0）、`src/runtime.ts`（`PiRuntimeAdapter`，session 管理 + 工具 schema），以及 `context-tools.ts`（ctx_* schema）、`model-config.ts`、`provider-auth.ts`、`thinking.ts`、`tool-result.ts`、`idle-watchdog.ts`；编译件 `runtime/pi/dist/` 是 gitignore 的构建产物（不入库，`forge doctor` 检查入口）
- 测试位置与写法：`runtime/pi/test/*.test.mjs`（`node --test`；`pnpm --filter @forge/pi-runtime test`），覆盖 model-config / provider-auth / thinking / tool-result / idle-watchdog / context-tools；另有 Rust 侧 `forge-runtime` 的 `MockRuntime` 与 CLI 集成测试，协议级验证用 `forge doctor` / 真跑 CLI

## 本项目的写法（附真实示例）
- 协议：一行一条 JSON-RPC 2.0；stdout 只写协议帧，日志走 `console.error`（stderr）；`main.ts` 里 `peer.onRequest` 分发到 `adapter.handle(method, params)`，`runtime.shutdown` 先响应再退出
- 方法集：`runtime.initialize`、`runtime.health`、`runtime.shutdown`、`models.list`、`session.create`、`session.prompt`、`session.abort`、`session.close`（见 `docs/RUNTIME_PROTOCOL.md`）
- 工具：仅暴露 Rust allowlist 中的自定义工具，`TOOL_SCHEMAS`（`runtime.ts`，ctx_* 在 `context-tools.ts` 的 `CONTEXT_TOOL_SCHEMAS`）用 `typebox` 定义参数；工具执行统一回给 Rust 的 `tool.execute`，不直接碰文件系统
- Pi 配置：`createAgentSession` + 空 `ResourceLoader`（禁用自动发现扩展/技能/模板）；`SessionManager.create` / `continueRecent` 持久化到 Rust 传入目录
- 事件：`agent.started`、`agent.textDelta {sequence,text}`、`agent.toolStarted`、`agent.toolFinished`、`agent.usage`、`agent.completed`、`agent.failed`、`agent.aborted`
- 构建：`pnpm build:runtime`（根目录）→ `pnpm --filter @forge/pi-runtime build`；运行 `node runtime/pi/dist/main.js`

## 配方：在本项目里怎么做
### 新增 / 修改一个自定义工具
1. `crates/forge-tools/src/lib.rs`：`TOOL_NAMES` 加名字 + 实现 handler（路径校验、写策略、审计）
2. `crates/forge-protocol/src/tools.rs`：需要的 wire 类型
3. `runtime/pi/src/runtime.ts`：`TOOL_SCHEMAS` 加 schema，并在 `defineTool` 注册（走 Rust `tool.execute` 调用）
4. `docs/RUNTIME_PROTOCOL.md` 的工具列表同步
5. 验证：`pnpm --filter @forge/pi-runtime test` + `pnpm build:runtime` + `PATH="$HOME/.cargo/bin:$PATH" cargo test --workspace`；`forge doctor` 确认 pi runtime 路径 ok

### 修改协议方法 / 事件
1. 先改 `crates/forge-protocol/src/runtime.rs` 与 Rust 客户端 `crates/forge-runtime/src/client.rs` / `process.rs`
2. 同步 `runtime/pi/src/runtime.ts` 与 `runtime/pi/src/main.ts`
3. 更新 `docs/RUNTIME_PROTOCOL.md`
4. `pnpm build:runtime` + `cargo test --workspace`；真跑一次 `./target/debug/forge doctor` 或 mock/replay 测试

## 禁忌与坑
- **stdout 不得打印日志或调试信息**：只允许 JSON-RPC 帧，否则 Rust 读取端解析失败（日志用 `console.error`）
- 不要启用 Pi 的内置工具（read/bash/edit/write 等），也不要给 `ResourceLoader` 加自动发现——所有工具必须经 Rust `ToolGateway`
- `runtime.shutdown` 要先响应再 `process.exit(0)`（`main.ts` 的 `setTimeout(..., 20)`），否则响应丢失
- `runtime/pi/dist/` 是 `forge doctor` 检查的入口；改完 `src/` 必须重新 `pnpm build:runtime`
- 不要把 `@mariozechner/pi-coding-agent` 升级出 0.73.1 而不同步 Rust 侧协议/测试（版本锁在 `runtime/pi/package.json`）
- 不要改根 `package.json` 的 workspace 结构或新增依赖而不经人工审核
- `session.create` 的 `tools` 为空/缺失时默认不暴露任何工具，不要改成默认全开

## 关键实践（该技术栈容易出错的点，≤ 8 条）
- 协议消息按行解析：发送时每条 JSON 后跟 `\n`，不要 pretty-print 多行 JSON
- `sequence` 递增用于 `textDelta` 排序；并发 session 各自维护序号（见 `SessionRecord`）
- 未捕获异常/未处理 rejection 会直接 `process.exit(1)`（`main.ts`），异步 handler 要 try/catch 转成 JSON-RPC error
- 路径相关操作一律交给 Rust 工具执行（工作区外路径由 Rust 拒绝）
- `AgentSession` 事件订阅需在 `session.close` 时 `unsubscribe()`
- `tools` 参数列表是 Rust 侧 allowlist 传下来的；只注册出现在参数中的工具
- 构建产物用 `tsc`（`tsconfig.json`），不要引入 bundler

## 经验规则（由 /retro 根据实际运行自动追加，每条注明日期和依据）
