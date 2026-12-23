# 架构审视：普通任务 vs 团队任务（Mission 2.0）

范围：`apps/desktop/ui`（TSX/状态/组件）与 `apps/desktop/ui/ext/ui-native`（Rust 路由 + mission 内核 + 运行器）。

## 1. 现状盘点

当前存在两套并行栈：

| 维度 | 普通任务（Chat Run） | 团队任务（Mission 2.0） |
|---|---|---|
| 入口/路由 | `/run` `/events` `/live` `/answer` `/approve` | `/mission/*`、`/mission/trace` |
| 后端执行 | `handlers.rs::start_run` / `run_agent_background`（~300 行） | `mission/runner.rs` worker + planner（~580 行） |
| 状态来源 | 内存 `LiveRun` + `runs/events/tool_calls` 派生 transcript | `mission_events` 事件溯源 + `p_*` 投影 + `mission_attempt_trace` |
| 前端状态 | `state/chat.ts`（718 行）+ `core` | `state/mission.ts`（262 行）+ `core` |
| 页面 | `ChatPanel`/`ChatTurn` | `MissionView`（676 行） |
| 任务列表 | 侧栏「最近任务」/ `RunsView` | 侧栏「团队任务」/ `MissionView` 列表 |
| 人机交互 | `UiApprovalGate`/`UiQuestionGate`/`UiPlanGate` + `ApprovalCard`/`QuestionCard`/`PlanApprovalCard` | Inbox（approval/plan_change/triage/env/redteam）+ 门禁 |
| 已共享 | `Composer`、部分 `format` 标签、`shared_runtime`、`ToolGateway`、`forge-store`、项目 `@`/规则读取函数 | 同左 |

Mission 内核（`mission/*.rs` 约 5k 行，其中 tests 1.8k）完全放在 NSH 宿主的 `ui-native` 里，不在根 Cargo workspace。

## 2. 主要重复/耦合问题

1. **Agent 会话执行重复 5 处**：`create_session` 出现在 `handlers.rs:1007`、`mission/runner.rs:222/463`、`model_once.rs:25`、`compact.rs:77`；`agent.textDelta/agent.completed` 事件循环有 4 份；模型解析有 `parse_model_param`、`model_from_settings`、`model_for`、前端 `parseModelValue`/`split_once("::")`；`ToolGateway::new` 有 3 处（handlers:892、runner:198/438、tool_retry:78）。
2. **上下文装配两套**：Chat 用 `project_instruction_items_for` + `mentions` + `repo_map` + memory/skills/budget（`handlers.rs`）；Mission `runner.rs::project_context` 自己拼规则/仓库地图/附件/对话，缺 knowledge/skills/ContextItem 预算。刚加的 nested AGENTS.md 支持两边分别接线。
3. **任务模型分裂**：`runs` vs `missions` 两种任务、两套状态词表、两套列表接口、两套轮询（`/live` 260ms vs mission 2s）、两套详情页与交互模型，导致 UI/后端重复状态映射、用户认知割裂（此前“普通任务/团队任务”体验不一致的根源）。
4. **流式/追踪协议不一**：Chat 依赖内存 `LiveRun` 事件；Mission 用 DB trace 表；UI 各有渲染与轮询实现，没有共享 `TaskEvent`/`TraceEntry` 与订阅抽象。
5. **交互模型不一**：审批/提问/计划批准（chat gates + dock）与 Mission Inbox/gate 是两套 DTO 与两层 UI。
6. **配置/Profile 分散**：UiSettings（model/thinking/approval/sandbox）+ Mission policy JSON 各存一份；前端传字符串 `provider::id`，后端多次解析。
7. **单文件过大 & 边界模糊**：`handlers.rs`（路由+聊天执行+上下文）、`store.ts`（10+ slice 聚合，509 行）、`chat.ts`（718 行）、`MissionView.tsx`（676 行）、`mission/service.rs`（650 行，持久化映射+恢复+learning 混在一起）。
8. **放置位置不利于复用/测试**：Mission 内核依赖 NSH 宿主，CLI/后台无法复用，根 `cargo test --workspace` 不覆盖；1.8k 行测试只在 ui-native 编译。
9. **残留死代码**：`format.ts` 的 `teamTaskLabel/teamTaskTone`、`UiSettings.teamMaxAgents/teamVerifyLevel/teamVerifyNodes`（core/types/lib.rs 仍在读写）已无 UI 使用。

## 3. 目标架构（抽象与复用）

新增共享服务层（先留在 `ui-native/src/services/`，稳定后可下沉到 workspace crate）：

- **`AgentSessionRunner`**：统一 `create_session → prompt → 事件循环 → usage → 超时/取消 → 关闭`，支持 `SystemPrompt/Prompt/Model/Thinking/Tools/PermissionPolicy/TraceSink/OnEvent`；返回 `{ text, usage, changed_files, tool_events, status }`。Chat run、Mission planner/worker、`model_once`、`compact` 全部调用它。
- **`ExecutionProfile`**：`resolve(settings, policy_json, task_override) -> { model: ModelRef, thinking_level, approval_policy, sandbox_tier, agent }`，后端唯一解析 `provider::id`；前端不再拼/拆字符串。
- **`ContextBuilder`**：输入 `(root, prompt, relevant_paths, agent/skills, attachments, budget)`，输出 `Vec<ContextItem>` + 渲染文本；统一 root/nested rules（已有）、mentions/repo_map、knowledge/memory、skills、附件、优先级裁剪；Chat 与 Mission 共用。
- **`ToolGatewayFactory`**：统一 workspace + write_scope + sandbox + approval/allowlist 的 gateway 构造。
- **`TraceSink` / `TaskEvent`**：统一 `{kind: tool|text|status|approval, tool?, text, ts}`；Chat 的 live 与 Mission trace 写同一模型，前端共享 `TraceList`。
- **`TaskView` + `TaskSource`**：
  ```rust
  struct TaskView { id, kind: Chat|Mission, project_id, title, status: TaskStatus, attention: Option<Attention>, updated_at, ... }
  trait TaskSource { fn list(&self, q) -> Vec<TaskView>; fn detail_meta(&self, id) -> TaskView; }
  ```
  后端提供 `/tasks` 聚合（ChatRunSource + MissionSource 适配器），状态/attention 映射统一；底层表暂不合并不影响后续演进。
- **`Interaction` 统一 DTO**：`{id, kind: approval|question|plan|gate|triage, blocking, title, payload, options, resolve_route}`；Chat gates 与 Mission Inbox/门禁都映射到它；前端共享 `InteractionDock`（并沿用已挂在 composer 上的展示位置）。
- **前端**：
  - `state/task.ts`：统一任务列表/详情轮询（带 `since` 增量、退避重连），Chat/Mission 只保留领域 action。
  - `components/task/`：`TaskList`、`TaskDetailShell`（Header/Summary/actions/composer slot）、`StatusSummary`、`TraceList`、`InteractionDock`；`ChatPanel`/`MissionView` 变为 Renderer + 专属区域。
- **Mission 内核下沉**：`ui-native/src/mission/{state,decide,events,scheduler,gates,plan_lint,plan,blackboard,tournament,redteam,triage,learning}` → workspace `crates/forge-mission`（+ `forge-store` 的 mission_store），`ui-native/src/mission/{api,service,runner}.rs` 仅做适配；CLI/daemon 可复用，根 `cargo test` 覆盖内核与多数单测。

## 4. 分批落地（行为不变优先）

**P0（低风险，先做）**
1. 抽 `AgentSessionRunner`，替换 handlers 聊天执行、runner planner/worker、model_once、compact 的会话循环；统一模型解析/ToolGateway 构造。
2. 抽 `ContextBuilder`，Chat 与 Mission runner 共用（含 nested instructions、mentions/repo_map、memory、附件、预算）。
3. 清理死代码（team 旧标签/设置字段）；前端抽 `TraceList`、`StatusSummary` 共享组件。

**P1（统一任务外壳）**
4. 后端 `TaskView/TaskSource` + `/tasks` 聚合接口；前端统一侧栏/任务页列表与 `TaskDetailShell`（Chat/Mission renderer 注入）。
5. 统一 `ExecutionProfile` 与 `Interaction` DTO；Mission Inbox/门禁复用聊天审批/提问卡片与 dock。
6. `state/task.ts` 统一轮询 + `TraceSink` 统一 trace 渲染。

**P2（结构性调整）**
7. Mission 内核迁移为 `crates/forge-mission`，ui-native 仅适配；补齐 workspace 级测试；CLI 可运行 Mission。
8. 拆分 `handlers.rs`、`mission/service.rs`、`store.ts`、`MissionView.tsx` 为领域模块；显式接口替代推断型巨型 AppState。
9. 评估是否将 Chat Run 迁到同一任务事件模型（先完成 P0/P1 再决定；避免一次性双写风险）。

**验收原则**：每步保持现有 API/行为兼容，新增抽象只替换实现；每步跑 `cargo test`、`nsh check`、`nsh test` 与两条真实 Pi smoke（`real_pi_mission_smoke`、`real_pi_mission_planner_smoke`）。

## 5. 实施进展（P0 第一批，已完成）

- **`services/agent_session.rs`**：统一 Pi 会话生命周期（create_session → prompt → 事件流 → usage → timeout/取消 → close），Mission worker/planner 与 `model_once` 已接入。聊天 `run_agent_background` 与 `compact` 的循环仍保留自定义实现（含 LiveRun 工具事件/审批等），列为本批下一切换点。
- **`services/profile.rs`**：`parse_model_ref / resolve_model / resolve_thinking` 统一 `provider::id` 解析及 settings→policy 覆盖顺序；Mission runner 已使用。
- **`services/context.rs`**：`base_context_items`（指令+mentions+repo map）供聊天使用；`rendered_workspace_context` 供 Mission planner/worker 使用（nested AGENTS.md、索引、repo map、附件）。
- **前端**：抽出 `components/task/TraceList.tsx`，Mission 概览与实时输出复用；清理旧 team 配置字段（`UiSettings.team*`、`format.teamTaskLabel/teamTaskTone`）及测试。
- **验证**：`cargo test ui-native` 92 passed（2 ignored 真实 Pi smoke 串行 `--test-threads=1` 通过），`nsh check` / `nsh test`（213 passed, 2 skipped）。

## 6. 第二批实施进展

- **P0 收尾**：
  - `services/gateway.rs::scoped_gateway` 统一 Mission worker/planner 的 ToolGateway 构造。
  - Chat `run_agent_background` 的 `create_session` 改用 `SessionSpec::into_params()`（会话参数构造与 mission/model_once 同源）；事件循环仍保留聊天特有的 LiveRun/工具/审批处理（下一切换点）。
  - `compact.rs` 保留 session.compact 专用调用（非 prompt 事件循环）。
- **P1 第一项（统一任务列表）**：
  - 后端新增 `/tasks/list`：`tasks::unified_tasks_json` 把聊天线程（按 threadId 分组）与团队 Mission 投影为统一 TaskView（`id/kind/title/status/projectId/updatedAt/...`），按更新时间排序。
  - 前端 `mergeUnifiedTasks` + `core.unifiedTasks`；Sidebar「最近任务」合并展示两类任务（团队任务带「团队」chip，点击分别走 `openMission` / `loadRun`，保留原有搜索与删除入口）；新增 `tests/unit/tasks.test.ts` 用例。
- **验证**：`cargo test ui-native` 92 passed（2 ignored 真实 Pi smoke 串行通过），`nsh check` 通过，`nsh test` 214 passed / 2 skipped。

## 7. 第三批实施进展

- **Chat 事件循环迁移**：`run_agent_background` 移除自建 `rx`/事件循环/`close_session`，改为调用 `services::agent_session::run_prompt_session`；LiveRun 文本/思考/工具/重试/压缩/usage、checkpoint、lease 续约、取消检测都通过 `on_event` / `on_tick` 闭包注入，`__cancelled__` 映射回 Cancelled。
- **compact**：会话创建改用共享 `SessionSpec::into_params()`（`session.compact` 专用调用保留）。
- **验证**：`cargo test ui-native` 92 passed（2 ignored），`nsh check`，`nsh test` 214 passed / 2 skipped。
- **剩余**：`ExecutionProfile` 全链路、统一 `Interaction`（Mission Inbox 复用聊天卡片/统一 dock）、`TaskDetailShell`、统一轮询；P2 内核迁 `crates/forge-mission` 与巨型文件拆分。

## 8. 第四批实施进展（P1 续）

- **ExecutionProfile**：`services/profile.rs` 新增 `ExecutionProfile` + `resolve_execution(settings, policy, explicit_thinking, explicit_approval)`，统一模型/思考/审批/沙箱的解析与校验；Mission worker/planner 使用 `resolve_execution`；Chat start_run 改用 `resolve_thinking_with`（含非法值报错）与 `resolve_sandbox_tier`；新增单元测试覆盖 policy > settings、显式覆盖与非法回退。
- **统一 Interaction**：`ApprovalCard` 支持可选标题/按钮文案/自定义 testID/隐藏「总是允许」；Mission Inbox 的可操作项（gateId / proposalId）直接复用 `ApprovalCard`（通过=pass、拒绝=fail），非操作项（triage/env/replan）保留信息行；消息摘要渲染 gate 中文名/计划变更原因。
- **统一轮询**：新增 `state/polling.ts::startTaskPolling`，store 用单一循环驱动 `/live`（260ms）与运行中 Mission 刷新（每 8 tick ≈ 2s），替代两个独立 setInterval。
- **验证**：`cargo test ui-native` 93 passed / 2 ignored；`nsh check`；`nsh test` 217 tests（215 passed, 2 skipped）。

## 9. 第五批实施进展（P2 第一步：Mission 内核下沉为 workspace crate）

- 新建 `crates/forge-mission`（workspace 成员）：`events/state/decide/pipeline/scheduler/guard/profiles/gates/judge/plan_lint/plan/blackboard/tournament/redteam/triage/service/learning/api` 全部迁入；测试随内核迁入（40 tests），ui-native 仅保留 Pi runner 桥接与 2 条真实 Pi smoke。
- 内核独立：去掉 `crate::now_ms` 依赖（自带 `now_ms`），`state` 内引用改为 `crate::events` 等；`ensure_recovered` 不再直接调用 runner，新增 `running_states()`，由 `mission::runner::ensure_recovered` 恢复后重新调度。
- 调度解耦：`forge-mission::set_schedule_hook/auto_schedule` 钩子由 ui-native `runner::enable()` 注册；内核/API 测试不触发真实 runner。
- 修复：核验类任务（kind verify/test/audit/review 或目标含 不修改/不要修改/只读/核验/校验）允许空 change set，决定层与 runner 共用 `guard::is_verification_only`，新增内核测试。
- 验证：`cargo test -p forge-mission` 40 passed；`cargo test ui-native` 54 passed / 2 ignored；两条真实 Pi smoke（`--test-threads=1`）通过；`nsh check` 通过。

## 10. 第六批实施进展（P2：拆分 MissionView）

- `MissionView.tsx` 拆为：
  - `MissionView.tsx`：页面壳（Header 标题/状态/模板/自治度 + NoticeBar + 详情/首页切换）。
  - `MissionDetailView.tsx`：任务详情（摘要条、tabs 概览/实时输出/任务图/时间线/成本、阶段/任务/尝试/门禁/Inbox/黑板/计划/分诊/发现项）+ 底部对话 Composer（继续对话/补充要求）。
  - `MissionHome.tsx`：任务列表 + 新建团队任务（模板/自治度选择 + 共享 Composer 创建）。
- 行为与 testID 保持不变；`nsh test tests/ui/mission.test.tsx` 6 passed，`nsh check` 通过。

## 11. 第七批实施进展（P2：拆分 handlers.rs）

- `handlers.rs`（1000 行）拆出两个领域模块：
  - `instructions.rs`（~580 行）：根/子目录 AGENTS.md/CLAUDE.md 发现、相关性选择、预算/压缩、nested 索引、memory index、`smart_compress_rules` 等；handlers 仅 `pub(crate) use` 重导出以保持既有路径与测试。
  - `chat_run.rs`（~500 行）：`run_agent_background` 会话执行、LiveRun 事件映射、工具调用/审批/上下文装配/记忆注入；handlers 保留 start_run/events/verify 等路由入口。
- `handlers.rs` 降至约 500 行；`cargo test ui-native` 54 passed / 2 ignored，`nsh check` 通过。

## 12. 第八批实施进展（P2：拆分 store.ts）

- `store.ts`（509 → 366 行）：Memory Center 相关状态与动作抽为 `state/knowledge.ts::createKnowledge(core)`（`knowledgeInstructions/knowledgeManifest/memoryPlaybook` + load/add/update/delete/toggle/experienceStatus/curate/fromExperience）；store 只做组装与导出。
- 验证：`nsh check` 通过；`nsh test` 176 passed / 2 skipped。

## 13. 收尾说明

- `TaskDetailShell` 以“共享组件组合”方式实现：Chat 与 Mission 已共用 `PageView/PageHeader/NoticeBar`、`Composer`（含项目/模型/思考/审批/附件/@/技能）、`ApprovalCard`、`TraceList`、`format` 状态/阶段/门禁标签、`startTaskPolling` 轮询；不再额外包一层 wrapper 组件。
- 总结：P0/P1 完成；P2 完成 Mission 内核 crate 化、MissionView/handlers/store 拆分；剩余仅为持续演进（更多页面细节统一、CLI 直接复用 forge-mission）。
