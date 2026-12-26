# Forge 仓库开发规范

Forge 是本地优先的软件工程 Agent 平台。NSH 桌面端负责交互，CLI 提供命令入口，Rust 负责业务决策、工具执行和持久化，Pi 子进程负责模型调用。桌面和 CLI 共享 Rust 服务。首次搭建见 [README](README.md#build--test)。

## 每次迭代

1. **确定验收行为。** 从用户实际入口写清触发动作、预期结果和要保留的行为。修复先复现，重构先核对公开接口，性能优化先记录相同输入下的基线。用户只要审核或方案时，交付证据与方案。
2. **定位已有实现。** 先看 `git status --short` 和相关 diff。按下表读对应的项目技能和一个相邻实现。改动共享符号前用 `codegraph explore <符号>` 查调用方和测试，索引缺失时用 `rg` 核对。路径、版本和命令以当前源码、清单与测试配置为准。
3. **沿一条调用链完成改动。** 从入口追到数据来源，在拥有该规则的模块实现一次，再接通受影响的调用方。同步类型、序列化、旧数据读取、测试桩和相关文档。纯展示改动止于组件。
4. **从入口验证。** 先跑能暴露问题的最小用例，再按影响范围验证。重试、取消、乱序、断连或部分失败会改变状态时，覆盖对应分支并检查持久化结果。
5. **复核交付。** 看 `git diff --check` 和最终差异，说明行为变化、实际验证和未覆盖项。用户要求提交时按任务路径或差异块暂存，检查 `git diff --cached`，沿用 `type(scope): summary`。保留其他在途修改。

## 从哪里开始

| 改动 | 入口与归属 | 按需阅读 |
|---|---|---|
| 桌面、设置、原生桥 | `apps/desktop/ui/App.tsx` → `src/store.ts` 组装各领域 → `src/api.ts` → `ext/ui-native/src/lib.rs` | [UI 规范](.claude/skills/stack-nsh-ui/SKILL.md) · [交互契约](docs/NSH_UI.md) |
| CLI、业务服务 | `apps/cli/src/main.rs` 分发到命令模块，`crates/forge-application/src/app.rs` 提供 `Forge`，领域类型在 `forge-domain` | [Rust 规范](.claude/skills/stack-rust-core/SKILL.md) |
| 对话、团队任务 | 桌面 `src/state/chat.ts`、`live.ts` 对应原生桥 `chat_run.rs` 与 `/live`。`src/state/mission.ts` 对应原生桥 `mission/`，`forge-mission` 决策与调度，`forge-mission-runner` 执行 | [架构与扩展入口](docs/ARCHITECTURE.md) |
| 工具与 Pi 会话 | `forge-protocol` 定义协议，`forge-tools` 实现网关，`forge-runtime` 管理会话，`runtime/pi/src/` 对接 Pi SDK | [Pi 规范](.claude/skills/stack-runtime/SKILL.md) · [协议](docs/RUNTIME_PROTOCOL.md) |
| SQLite 与恢复 | `crates/forge-store/src/` 管理读写，`crates/forge-application/src/recovery.rs` 协调恢复 | [存储规范](.claude/skills/stack-database/SKILL.md) |

## 实现范式

### 桌面功能

以下路径相对 `apps/desktop/ui/`。用代码图搜索作为纵向示例，沿 `src/components/GraphView.tsx` → `src/state/graph.ts` 的 `searchGraphSymbols` → `/graph/search` → `ext/ui-native/src/engineering/graph.rs` → `EngineeringGraphService` 查找实现。交互测试在 `tests/ui/shell.test.tsx`。

- **页面。** 主导航在 `src/lib/navigation.ts` 和 `App.tsx` 注册，设置页在 `src/lib/settings.ts` 和 `src/components/SettingsDialog.tsx` 注册。让 `PageOutlet` 按页面 ID 挂载 `render`，用 `load` 和 `reloadOn` 声明加载动作和刷新依赖，避免在组件里重复请求。
- **复用。** 先查 `src/ui/` 中的 `page.tsx`、`shadcn.tsx`、`primitives.tsx` 和应用主题 `theme.json`。领域专用组件放 `src/components/<领域>/`。组件只声明用到的状态或回调，参考 `src/components/graph/SymbolDetail.tsx` 的 `GraphPanelState`。
- **状态。** 表单草稿等局部状态归组件，纯转换归 `src/lib/`，领域状态和异步动作归 `src/state/<领域>.ts` 的 `createXxx`。跨域共享信号放 `core.ts`，`createAppState` 负责组装和注入。已有模块优先扩展，只有出现实际共享需求才提取公共组件或服务。
- **异步与路由。** 请求前捕获项目、任务或选择标识，返回时核对标识和请求顺序。项目切换时在 `resetProjectState` 清理相关缓存。通过 `api(route, body)` 调用 `ForgeApi.request`，已有前缀下的操作加到对应 Rust handler，复用参数校验。同步 `src/types.ts` 与 `tests/support/forgeMock.ts` 的相关契约。

### Rust、运行时与数据

- 入口处理参数、错误和展示，共用业务规则下沉到所属 Rust 服务。普通运行与 Mission 分别沿各自的状态转换处理。桌面与 Mission 共用 `forge_runtime::session::run_prompt_turn`，按 `sessionId` 和 `invocationId` 隔离事件，结束时释放本次持有的资源。
- 工具走 `forge_protocol::tools::ToolHandler` 与 `ToolGateway`。保留工具白名单、审批、写入范围、路径校验和 `expected_hash` 校验。变更协议时核对 Rust 与 Pi 两端，Pi 的 stdout 只写 NDJSON 协议帧。
- 通过 `Storage` 读写。迁移只追加 `migrations/NNNN_*.sql`，按顺序注册到 `MIGRATIONS`。状态与对应事件在同一事务提交。恢复写入核对租约和代次，测试使用临时数据目录。

## 验证与维护

从仓库根目录运行 `scripts/agent-test.sh affected HEAD` 查看工作区建议。跨层改动按实际调用方合并验证范围。

| 影响范围 | 命令 | 覆盖 |
|---|---|---|
| Rust、CLI、迁移 | `scripts/agent-test.sh run rust` | 根 Cargo 工作区，可先用 `cargo test -p <crate>` 定位 |
| 桌面 TSX 或原生桥 | `scripts/agent-test.sh run ui` | 依次运行 `nsh check` 和 `nsh test`，含原生桥测试。同一时间只跑一个 NSH 运行器 |
| Pi、工具或通信协议 | `scripts/agent-test.sh run runtime` | 先构建 Pi 再运行 Node 测试，Rust 端同步跑 `rust` |
| Rust 和桌面 | `scripts/agent-test.sh run full` | `rust` 与 `ui`，涉及 Pi 时另跑 `runtime` |

脚本复用成功缓存，强制重跑用 `scripts/agent-test.sh --force run <scope>`。界面布局或原生交互按 [桌面说明](apps/desktop/ui/README.md) 在 macOS 宿主验收。纯文档改动核对链接、符号和命令。

提交排除 `.nsh/`、`target/`、`dist/`、`node_modules/`、密钥和本地数据库。迁移、工具审批、通信协议、宿主鉴权和数据删除按项目约定标明人工审核点。

公共边界变化时同步 [架构图](docs/ARCHITECTURE.md) 和对应领域规范。跨领域约定只维护本文件，历史经验和术语按需检索 `.agent/memory.md` 与 `.agent/glossary.md`。
