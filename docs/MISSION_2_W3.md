# Mission 2.0 — W3 阶段与门禁（已实现部分）

日期：2026-12-23

## 已实现

### 1. 流水线门禁模板（`pipeline.rs`）
- `stage_gates(kind)` 顺序门禁：
  - `spec`: human `spec_approval`
  - `plan`: mechanical `plan_lint` → review `architect_review`（`risk>=medium` 时执行，否则 skipped）→ human `plan_approval`
  - `implement`: mechanical `tasks_merged`
  - `verify`: mechanical `tasks_merged` → human `acceptance`
  - `deliver` / `repro` / `baseline` / `retro`: 无门禁（自动通过）
- 调度器只在 `implement` 阶段派发 worker；plan/verify 阶段不会提前启动任务。

### 2. Gate Runner / Reconcile（`gates.rs`）
- 事件：`gate.opened`、`gate.waiting_human`、`gate.waiting_review`、`gate.finished`（passed/failed/skipped）。
- 门禁按顺序执行，失败即止；阶段通过后自动进入下一阶段，最后一个阶段通过发 `mission.completed`。
- 机械门禁：`plan_lint`（无任务时保持 pending，任务加入后重评）、`tasks_merged`（全部任务 merged 才通过，否则保持 pending）。
- 人门禁：打开阻塞型 Inbox 项（`payload.gateId` 绑定 gate），`/mission/inbox/answer` 或 `/mission/gate` 决策后继续；失败则 `stage.failed + mission.failed`。
- review 门禁：打开 `waiting_review`，由 `SubmitReview` 写入评审结果。
- 门禁失败不会继续调用评审（`plan_lint` 失败时不会打开 `architect_review`）。

### 3. plan-lint（`plan_lint.rs`）
- 规则：PL001（id/目标/verifyLevel/profile/未知依赖）、PL002 环路、PL005 无依赖任务写范围重叠、PL006 锁定路径、PL007 高风险 verifyLevel<3、PL009 非 meta 任务缺 write_scope、PL010 过大任务 warning、PL011 未映射 AC warning、PL012 关键路径占比 info。
- 输出 `{passed, errors[], warnings[], infos[]}`，随 `gate.finished.result` 持久化。

### 4. 评审判定（`judge.rs`）
- 代码判定 `judge_review(input, required)`：
  - schema 非法 → `Invalid`（命令返回错误，状态不变）
  - 必需检查项缺失 → `Incomplete`（命令返回错误，不得通过）
  - 有阻塞 escalation → `WaitingHuman`（打开 escalation Inbox，gate 保持 waiting_review）
  - 有 open blocker → `Revise`（gate failed + stage failed + mission failed）
  - 其余（含 warning/suggestion/waived blocker）→ `Approve`（gate passed，继续下一门禁）
- `SubmitReview` 命令与 `/mission/review` 路由。

### 5. Inbox 与 API
- 新增 `/mission/review`、`/mission/inbox/answer`；`/mission/gate` 限制只对 `waiting_human` 的 gate 生效，并同步回答绑定的 Inbox 项。
- Inbox 幂等（同 id 不重复插入）。

### 6. 前端（`MissionView`）
- 待处理 Inbox 项增加「通过 / 拒绝」按钮（`inbox-pass-<id>` / `inbox-fail-<id>`），调用 `/mission/inbox/answer`。
- 门禁状态、阶段状态实时显示在 Mission 详情。

## 测试

- `cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml mission` → **26 passed**：
  - plan_lint 失败 → gate failed + stage failed + mission failed，且未打开 architect_review
  - 低风险任务门禁顺序：plan_lint passed → architect_review skipped → plan_approval waiting_human；审批前无 attempt
  - 中风险任务：SubmitReview 漏检报错、blocking escalation 打开 Inbox、warning 可 Approve、open blocker Revise 失败
  - 完整流程：plan 审批 → implement 调度/提交/合并 → implement 门禁通过 → verify（tasks_merged + acceptance）→ deliver → completed
  - W2 调度/预算/越界/锁定/API 用例在门禁语义下全部通过（在 Start 后审批 plan_approval 再调度）
- `cargo test --manifest-path ...` 全量 → **77 passed**
- `nsh test` → **195 passed**
- `nsh check` → 无类型错误

## 尚未完成（W4 起）

- 真实 Agent 执行器（Pi session attempt 执行、spec/plan 阶段由 product/pm Agent 产出任务与验收测试、verify 阶段真实跑测试）。
- 时间机器（LayerFS 快照/回滚/分叉）、指挥台（图/泳道/时间线/接管/成本图）、黑板、活计划、竞赛、红队、分诊、自治度/触发器、学习飞轮。
- 评审 gate 目前由 API 驱动；未来由 architect/redteam Attempt 调用 submit_review 生成 ReviewInput。
