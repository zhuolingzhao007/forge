# Mission 2.0 — W5 协同智能（黑板 / 活计划 / 失败分诊）

对应设计文档 §6 黑板、§7 活计划、§11 失败分诊。实现位于 `apps/desktop/ui/ext/ui-native/src/mission/`。

## 黑板（`blackboard.rs`）

- 事件：`bb.posted`、`bb.superseded`；状态 `blackboard: BlackboardEntry[]`（kind/key/version/status/value/author/evidence/ts）。
- 命令：`Command::PostBlackboard { kind, key, value, author, evidence, expectedVersion }`。
  - 乐观并发：`expectedVersion` 不匹配最新版本返回错误；每次写入 version+1，旧 active 条目置 superseded。
  - kind 限定 `contract | decision | fact | ownership | question | risk`。
- 契约变更传播（`contract` kind，旧版本存在时）：
  - 结构化 diff：参数（按 name：删除/改类型/新增必填为 breaking，新增可选为 additive）、对象字段增删/类型变化、errors 等集合增删。additive ── 只给 running 消费方发 `human.steer` 通知；breaking：
    - ready/blocked/planned → `task.staled`
    - running（有活跃 attempt）→ `human.steer` 通知适配
    - verifying（submitted attempt）→ `attempt.rejected` + `task.staled`
    - merged → 自动生成 follow-up 任务 `<task>-contract-<version>`（同 writeScope/readScope/verifyLevel，consumes 新契约），可被调度继续执行
- API：`POST /mission/blackboard/post { id, kind, key, value, author?, evidence?, expectedVersion? }`。

## 活计划（`plan.rs`）

- 事件：`plan.versioned`、`plan.change_proposed`、`plan.change_applied`、`plan.change_rejected`、`task.superseded`。
- 状态：`planVersion`、`planProposals[]`。
- 命令：`Command::ProposePlanChange { proposal }`、`Command::DecidePlanChange { proposalId, approved, feedback }`。
  - proposal kind：`add_task | split_task | remove_task | change_scope | change_deps`
  - 应用前用 `scheduler::validate_plan` 重校验（依赖存在/无环/范围重叠/锁定路径/高风险 verifyLevel 等）；运行中/已合并任务不可被替换。
  - 自动批准条件（全部满足）：autonomy ≥ L2；不改变 AC 映射（移除/新增任务均无 `acIds`）；新 writeScope 落在 `policy.allowedWriteScopes`（如配置）；风险等级不上升；成本增量 < 剩余预算 15%；token/ETA 估算增量 < 20%。否则进入待处理 Inbox（payload 带 proposalId）。
  - Inbox 回答：`/mission/inbox/answer { id, inboxId, decision: pass|fail, feedback? }` → 批准应用 / 拒绝记录。
- API：`POST /mission/plan/change { id, proposal }`。

## 失败分诊（`triage.rs`）

- 事件：`triage.recorded`；状态 `triage: TriageRecord[]`；在 `FailAttempt` / 越界 `SubmitAttempt` / `RejectAttempt` 时自动触发。
- 确定性分类：env（ENOSPC/EADDRINUSE/ETIMEDOUT/缺依赖/缓存损坏）、policy（越界/锁定路径）、flaky、spec_ambiguity、test_wrong、design_flaw、impl_bug、unknown。
- 路由：
  - env：首次自动重试（`env_retry:<action>`：gc/port/backoff/reinstall/cache），同一任务二次失败进 Inbox（kind `env`）。
  - impl_bug：attempts < 3 自动重新入队（`retry_worker`）；≥3 进 Inbox（kind `triage`）。
  - spec_ambiguity / test_wrong / design_flaw / unknown：直接进阻塞 Inbox（kind `triage`）。
  - policy / flaky：只记录，不自动重试。
- 循环断路：相同失败签名（数字归一化 + 截断）累计 ≥ 3 次时，自动打开阻塞 Inbox（kind `replan`，payload 含 signature/count），每个签名只开一次。

## UI

Mission 详情概览新增：**黑板**（kind/key/version/状态/value）、**计划变更**（proposal id/kind/reason/status）、**失败分诊**（task/category/action/confidence/repro）；页脚显示计划版本。计划变更 Inbox 用同一「通过/拒绝」按钮走 `/mission/inbox/answer`。

## 验证

- `cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml` → **85 passed**（其中 mission 34，含 W5 新增 4 项：版本冲突+契约传播、运行中 steer+merged follow-up、活计划自动批准+Inbox、env 重试+断路+歧义分诊）。
- `nsh test` → **204 passed**（mission UI 4 项，含黑板/计划变更/分诊渲染断言）。
- `nsh check` 通过。
