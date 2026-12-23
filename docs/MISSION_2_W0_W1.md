# Mission 2.0 — W0 核实与 W1 内核记录

## W0 假设核实（2026-12-23，基于当前仓库代码）

| # | 假设 | 现状 | 结论 / 降级 |
|---|---|---|---|
| H1 | Pi SDK 支持 session、自定义 tool、指定模型、事件流、abort、steer | `runtime/pi/src/runtime.ts` 声明 capabilities=`sessions, streaming, custom-tools, abort, usage`；无 steer / followUp | **steer 不成立**：只能在 turn 边界重启/新加 prompt 注入；W4 前用 abort + 重新 prompt |
| H2 | LayerFS 支持 snapshot/branch/diff/只读挂载/rollback/drop | `forge-workspace/src/layerfs.rs` 的 `LayerFsRun` 提供 `fork_task / commit_task / task_diff_entries / task_changed_paths / merge_task / abort_task / export_kept / finish` | branch/diff/合并/中止可用；**通用 snapshot/rollback/drop 与只读挂载未在 Rust 封装暴露**，W4 时间机器需补封装或降级为 diff+哈希 |
| H3 | 按 session 指定模型，模型有 `family` | `models.list` 可换取可用模型；`models.json` 结构无 `family` 字段 | 可按模型路由；**异族约束降级为“换模型”**并提示 |
| H4 | Rust 后端常驻，Mission 不依赖前端存活 | `ui-native` 运行在桌面宿主进程内，`tokio_rt` 线程随宿主退出 | **不成立**：应用退出即中断；等待后续 daemon/CLI 宿主 |
| H5 | `plan-lint.py` 可输出稳定 JSON | 仓库无此脚本 | **直接用 Rust 实现 plan-lint 规则**（W3） |

## W1 已实现范围

- 迁移 `0028_mission_kernel`：旧 `missions`/`mission_handoffs` 改名 `legacy_*`；新增 `missions`、`mission_events`、`mission_snapshots`、`p_stages/tasks/attempts/gates/inbox`（复合主键按 mission 维度）。
- `forge-store::mission_store`：事件追加 + 投影重写 + 任务行在同一事务内提交；快照存取；幂等键查询；列表/归档。
- `ui-native/src/mission/`：
  - `events.rs` 事件枚举与点分事件名（mission.created/started/paused/resumed/cancelled/completed/failed、stage.*、gate.*、inbox.*）
  - `state.rs` 纯 reducer + `replay`（事件溯源）
  - `decide.rs` 命令校验（Create/Start/Pause/Resume/Cancel/OpenGate/DecideGate/OpenInbox/AnswerInbox）
  - `pipeline.rs` 五套模板（quick/standard/full/bugfix/refactor）与确定性 Intake Advisor
  - `service.rs` 每 Mission 串行锁（等价 actor 串行邮箱）、幂等键、每 200 事件快照、崩溃恢复（running → paused/interrupted；自治度 ≥ L2 自动恢复；L0/L1 停留 paused）
  - `api.rs` 路由：`/mission/advise|list|create|detail|events|start|pause|resume|cancel|archive|answer|gate`
- `/bootstrap` 返回 `missions` 并执行一次进程级恢复（`ensure_recovered`）。
- 测试：`mission::tests` 10 个（生命周期、非法转换、幂等、事件重放一致性、崩溃恢复、快照一致性、gate 推进到 completed、inbox、API 校验、reducer 确定性）；`forge-store`/`forge-application`/`ui-native` 全量通过。

## W1 前端与旧团队清理（已完成）

- 新 `MissionView`（团队页）：Mission 列表、新建（目标/模板/自治度）、详情（阶段时间线、门禁、待处理、启动/暂停/继续/取消/归档/刷新）。
- 侧栏「团队任务」区块与任务页统一列表加入 Mission 行（点击进入 Mission 详情）；不再出现「团队规划 / 团队任务」普通 run 任务。
- 旧团队后端 `team.rs` / `team/{plan,run,live}.rs` / `team_tests.rs`、`/team/plan`、`/team/start`、`/live` teams、`RunDetail.team` 全部删除；旧 `UiQuestionGate`/`UiApprovalGate` 的 team task 分支移除。
- 旧团队前端 `state/team.ts`、`components/team/*`、`lib/teamPlan.ts`、`Settings → 团队默认`、`tests/ui/team.test.tsx`、`teamPlan`/设置草稿 team 测试全部删除；对话 `PlanCard` 改为「创建团队任务」并导航到 Mission。
- 测试：`nsh test` 178 passed；`nsh check` 通过；ui-native 62 passed（mission 11）；forge-store/forge-application 全过；真实窗口确认团队页为 Mission Control（空态 + 新建按钮）。

## 尚未完成（后续波次）

- W1 SSE：桌面桥暂以 `/mission/events?since=` 拉取替代，SSE/WS 推送待接入。
- W2–W8：Profiles/GuardedFs、DAG 调度与合并队列、Gates/plan-lint、黑板/活计划、时间机器、竞赛/红队/分诊、自治度/触发器、指挥台全视图、学习飞轮（均未开始）。
