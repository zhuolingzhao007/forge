# 项目说明（给 agent 看的）

@AGENTS.md

## 项目记忆（自动维护，勿删此行）
@.agent/memory.md
@.agent/glossary.md

架构、组件复用、迭代流程和验证范围以 [AGENTS.md](AGENTS.md) 为准。下列内容补充 Claude 本地开发与验收操作。

## 常用命令
- 安装依赖：`pnpm install --frozen-lockfile && pnpm build:runtime`（Rust 依赖由 cargo 自动下载）
- 构建：`PATH="$HOME/.cargo/bin:$PATH" cargo build`；运行时 `pnpm build:runtime`
- 测试加速：`scripts/agent-test.sh list`（scope：`full` / `rust` / `ui` / `runtime`）；`scripts/agent-test.sh affected <base>`；二次运行命中成功缓存
- 代码检索：`codegraph explore/query/node/affected`（索引在 `.codegraph/`；合并或切分支后先 `codegraph sync`，缺失时 `codegraph init`）

## 如何实际验证（verifier 真实运行时使用）
- 桌面 UI 使用 macOS NSH 宿主，原生交互通过 NSH 验证。CLI 可独立运行。
- CLI 冒烟：
  - `./target/debug/forge doctor --data-dir <临时目录>` → 输出 database migrations / node / pi runtime 三行 `ok`
  - `./target/debug/forge snapshot --data-dir <临时目录> --json` → 输出 `{"projects":[],"runs":[],"sequence":0}`
  - 注意：需先 `pnpm build:runtime` 生成 `runtime/pi/dist/main.js`
- 桌面 UI 启动：`cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh run .`
  - 代码更新不需要重启宿主：`--auto-reload` 会在宿主运行时原地重建 Rust/TSX（日志：`the app's Rust code changed: building it while the app runs`），窗口不会关闭。`scripts/restart-ui.sh` 在已有 dev host 时只触发原地重建，没有宿主时才用 launchd 后台拉起；不要为更新代码去 kill `nsh run` / `launchctl remove` 当前宿主（会连带杀掉 app 内的 agent，重启步骤也可能执行不到）。只有宿主卡死时才用 `scripts/restart-ui.sh --force`。
  - 该环境已验证可启动并连接；无 HTTP 健康检查地址
- UI 类型检查：`cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh check`（已验证）

## 需要人工审核的改动
- 数据库迁移（`migrations/` + `forge-store`）
- 工具网关策略 / 审批（`forge-tools`）、运行时协议 wire 变更（`forge-protocol`、`docs/RUNTIME_PROTOCOL.md`）
- `forge-host` 的 token 鉴权
- 删除数据的逻辑（storage gc、recovery 对编辑日志的判定）
