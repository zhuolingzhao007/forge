# 项目术语表

由 product 角色维护：把用户的日常说法对应到本项目中的准确含义。所有 agent 开工时自动读取，避免同一个词被理解成不同的东西。

| 用户的说法 | 本项目中的准确含义 | 首次出现 |
|---|---|---|
| Forge | 本项目整体：local-first 软件工程 agent 平台（NSH 桌面 UI + CLI + Rust 核心 + Pi 运行时） | README.md |
| Run | 一次 agent 运行（`runs` 表 / `forge run` / UI 会话记录），持久化事件与工具调用 | crates/forge-application |
| Task / Plan | `forge team --plan plan.json` 的任务图节点与拆分方案；任务有 `write_scope`/`depends_on`/`resources` | README.md |
| 验证等级 L1–L5 | 验证深度级别（L1 type-check … L5 verify / integration），由 `.agent/project.toml` 或 Cargo/npm 回退计划选择 | crates/forge-verification |
| ToolGateway | Rust 侧唯一工具执行与策略层，所有读写/命令都经它（路径白名单、hash 冲突保护、审批、写范围检查） | crates/forge-tools/src/lib.rs |
| Pi / Pi Runtime | Node.js 子进程运行时（`runtime/pi`，`@mariozechner/pi-coding-agent` 0.73.1），负责模型调用与 agent loop | docs/RUNTIME_PROTOCOL.md |
| nshm | NSH 原生模块（Rust 编译成供 TSX 调用的模块）；本项目为 `apps/desktop/ui/ext/ui-native`（`ForgeApi`） | apps/desktop/ui/README.md |
| NSH | 桌面应用框架（0.10.1），TSX + Rust，`nsh run/check/test` 命令 | apps/desktop/ui/README.md |
| RunReport | `forge inspect <run-id>` 的指标汇总（wall/cumulative/by-kind、tool calls、重复读、验证结果） | crates/forge-observability |
| Mission / Handoff | 跨 run 的目标与交接上下文（`missions` / `mission_handoffs`），`forge mission ...` | crates/forge-application |
| Readiness audit | `forge audit` 的 8 维度评分，写入 `.agent/readiness.md` | crates/forge-knowledge |
| ChangeSet | 每个任务从 edit 日志推导的 created/modified/deleted 文件集与合作指纹 | crates/forge-workspace/src/changeset.rs |
| Worktree / Isolated Slot | 隔离工作区槽位（由 `SlotPool` 统一提供，替代旧 git worktree 池） | crates/forge-workspace/src/slot_pool.rs |
| Retro | `forge retro <run-id>` 从持久化事件生成候选经验，需人工 approve/reject | crates/forge-knowledge |
| Context Mode | 原生上下文精简模式：opt-in 开启 `ctx_*` 工具，把大输出/文件/日志索引到本地 SQLite（workspace scope），模型只拿预览与搜索结果（`docs/CONTEXT_MODE.md`） | crates/forge-tools/src/tools_context.rs |
| SlotPool | 团队工作区隔离后端（`crates/forge-workspace/src/slot_pool.rs`，固定槽位 + APFS CoW，默认 `isolation: slot`；外部 LayerFS 已于 2026-12-25 移除）：与内部 Fabric 逻辑层（`forge fabric layer`/`VirtualWorkspace`）不是同一个东西 | 2026-12-25 |
