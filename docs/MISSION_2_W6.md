# Mission 2.0 · W6 质量重武器（实现记录）

范围：红队、竞赛、分叉 what-if。实现落在 `ui-native/src/mission/`，与 W1–W5 内核共用事件日志、投影与 reconcile。

## 竞赛（tournament.rs）
- `tournament.started / tournament.judging / tournament.judged`、`attempt.superseded` 事件。
- `Command::StartTournament { task_id, variants, mode }`：要求 mission running、任务 ready/blocked/planned、依赖已 merge、无活跃竞赛；变体 2–3 个（可从 `policy.competition.variants` 解析），预算一次性预留 N 份估算；生成 `T1-v1 / T1-v2` 独立 attempt。
- 调度器在任务存在 running/judging 竞赛时跳过该任务；竞赛期间变体提交后任务保持 running，全部变体终结后产生 `tournament.judging`。
- `Command::JudgeTournament { ranking, rationale }`：只接受 submitted 变体；优胜者 `AttemptAccepted + TaskMerged`，其余 submitted 变体 `AttemptSuperseded`。
- `trigger_score`（关键路径 + 高风险 + 重试历史 + 共享契约 + 用户标记）与 `resolve_variants` 为纯函数。
- API：`/mission/tournament/start`、`/mission/tournament/judge`。

## 红队（redteam.rs）
- `verify` 阶段新增 review gate `redteam`（高风险、`policy.redteam=true` 或 autonomy≥L3 触发，否则 skip）。
- `Command::SubmitRedteamReport`：要求 gate=waiting_review；报告校验（kind 白名单、outcome held/breached/uncertain、空/超 200 条直接报错，永不当通过）。
  - 全部 held → gate passed；
  - 仅 uncertain → gate waiting_human + Inbox（`redteam`）等待人工裁决；
  - 任一 breached → `finding.opened`（blocker）+ `regression.added`（回归测试只增不减）+ 按 `targetAc` 定位任务 stale + gate failed；mission 保持 running，可用回滚/修复流程重做。
- `FindingOpened / RegressionTestAdded` 事件与 `findings / regression_tests` 状态投影。
- API：`/mission/redteam/report`。

## 分叉 what-if
- `mission.forked`、`mission.fork_adopted` 事件；子任务复制父任务事件流（独立 id、`parentId`、`forkSeq`）、独立预算份额（父剩余成本 25%）、`forkVariant`（plan_override / model_override / constraint_change）写入 policy。
- Service `fork`（最多 3 个活跃子分叉）、`adopt_fork`（父任务 `ForkAdopted` 合并子进度 + 子任务归档）、`compare`（父/子 planVersion、任务、合并数、attempt、成本、findings、regression 差异）。
- API：`/mission/fork`、`/mission/fork/adopt`、`/mission/compare`。
- UI：任务详情新增“分叉 / 采纳回父任务”按钮；概览展示发现项、红队回归测试、竞赛列表。

## 验证
- `cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml` → **88 passed**（mission 37，含 W6 新增 3 个集成测试）
- `nsh test tests/ui/mission.test.tsx` → **5 passed**（新增 fork/adopt 用例）
- `nsh check` → 无类型错误
