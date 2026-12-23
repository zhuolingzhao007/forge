# Mission 2.0 — W2 可靠并行（已实现部分）

日期：2026-12-23

## 已实现

### 1. Profiles 与权限（`mission/profiles.rs`）
- 12 个内置 Profile：product / pm / architect / worker / integrator / verifier / redteam / triager / replanner / judge / scribe / retro。
- 字段：`tier`、`write_mode`（TaskScope / RedteamOnly / MergeOnly / DocsOnly / None）、`bash` 级别、`submit_tools`。
- `allows_write(profile, path, task_scope)`：按 Profile 写入模式 + 任务 scope + 默认锁定路径判定。

### 2. 范围/锁定闸（`mission/guard.rs`）
- 路径归一化（拒绝绝对路径、`..` 逃逸）；段内 `*` / `?` 与跨段 `**` glob 匹配。
- `check_changes(profile, write_scope, changed_files, locked)`：越界文件、锁定路径（`.git/**`、`.agent/**` + Mission `policy.lockedPaths`）、空变更集一律拒绝（闸 1/3 的确定性版本）。
- `scopes_overlap`：用于计划校验 PL005 与运行期所有权冲突判断。

### 3. DAG 计划校验与调度（`mission/scheduler.rs`）
- `validate_plan`：PL000 空计划、PL001 重复/未知依赖/未知 profile/空目标、PL002 环、PL005 无依赖任务写范围重叠、PL006 写范围命中锁定路径、PL007 高风险任务 verifyLevel < 3。
- `reconcile_events`（Reconcile 语义，非持久化 effect 队列）：Mission `running` 时按并发上限（`policy.maxAgents`，默认 3）、依赖全部 `merged`、写范围不与其他活跃任务冲突、预算预留额度未超限，产出 `task.ready` / `task.started` / `attempt.queued` / `budget.reserved`。
- 每次命令（AddTasks / Attempt 提交/接受/失败 / Start / Resume / 恢复）后服务自动循环 reconcile（最多 16 轮），新解锁的下游任务立即调度。

### 4. Attempt 生命周期、预算与合并（events/state/decide/service）
- 事件：`task.added|ready|started|merged|failed`、`attempt.queued|started|submitted|accepted|rejected|aborted`、`budget.reserved|spent|released`。
- 命令与路由：
  - `/mission/tasks/add`（批量 TaskCard，planVersion）
  - `/mission/attempt/start`（queued → running）
  - `/mission/attempt/submit`（范围/锁定校验；通过 → submitted + budget.spent + budget.released；失败 → rejected + task.failed + released）
  - `/mission/attempt/accept`（submitted → accepted + task.merged，随后 reconcile 解锁下游）
  - `/mission/attempt/reject`（submitted → rejected + task.failed）
  - `/mission/attempt/fail`（queued/running → aborted + task.failed + released）
- 预算账本（`budgetLedger`）：预留—结算模型；`maxTokens` / `maxCostUsd` 上限来自 Mission budget（兼容 `tokens` / `costUsd` 键）；超限不调度。
- 调度在 `AddTasks` 时处于 draft 不触发，`/mission/start` 后开始；暂停/恢复保留 queued attempt。

### 5. 前端
- `MissionView` 展示：任务列表（id、目标、状态、profile、verifyLevel、尝试次数、依赖、writeScope）、执行尝试（id、profile、tokens、状态）、预算（spent/reserved tokens）。
- 类型 `MissionDetail` 增加 `MissionTaskCard / MissionTask / MissionAttempt / MissionBudgetLedger`。

## 测试

- `cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml` → **73 passed**（mission 22：调度并行上限 2、依赖解锁、ready 事件、out-of-scope 拒绝、locked 拒绝、预算阻塞与释放、API tasks/attempt 流程、快照/恢复/幂等回归）
- `nsh test`（全部 UI）→ **190 passed**
- `nsh check` → 无类型错误
- dev host 已自动重建 Rust + App.tsx（9.9s / 117ms）。

## 尚未完成（W2 尾 / W3 起）

- 真实 Pi session 的 Attempt 执行器（profile 注入、custom tools、GuardedFs 包装 bash、超时 watchdog、budget 实测回写）；目前由内核 + 确定性测试驱动。
- 真实 LayerFS branch/merge 与 merge queue/integrator attempt；目前 scope 校验在提交侧完成，合并为内核 `task.merged`。
- verify_level 自动执行、Gate 运行器、`plan_lint` 完整规则、`judge_review`（W3）。
- 全局跨 Mission 调度（优先级/关键路径/aging/令牌桶）与项目画像 `.agent/profiles/*.yaml` 覆盖。
- SSE/WS 推送（仍以 `/mission/events?since=` 拉取代替）。
