# Mission 2.0 · W7 进化与自治（实现记录）

范围：触发器（L4 入口经手动触发 API）、Playbook、估算校准；项目画像/经验晋升复用既有知识层，后续接入。

## 触发器（`mission_triggers`，迁移 0029）
- `TriggerSpec { source, pipeline, autonomy(≤L3), objectiveTemplate, policy, budget, rateLimitPerHour, rateLimitPerDay }`。
- 校验：source 枚举、pipeline 合法、autonomy ≤ L3、objectiveTemplate 必填。
- `trigger_save` / `trigger_list` / `trigger_toggle` / `trigger_fire`：
  - `trigger_fire` 渲染 `{{param}}` 模板后创建 Mission（actor=trigger）；
  - 去重：同 `dedupeKey` 1 小时内直接返回 `{skipped:true, reason:"duplicate"}`；
  - 限频：按历史记录检查每小时/每天上限（保留 24h 记录）；
  - 连续 3 次创建失败自动停用触发器；启用时清零失败计数。
- API：`/mission/trigger/list|save|toggle|fire`。

## Playbook（`mission_playbooks`）
- `playbook_save { missionId, name, tags }`：从 Mission 状态抽取 `pipeline / autonomy / policy / budget / title / 非 stale 任务卡` 骨架。
- `playbook_apply { playbookId, projectId?, objective? }`：以骨架创建 Mission、写入 `policy.playbookId` 并调用 `AddTasks` 恢复任务图；使用次数累加，完成时 `success` 累加。
- API：`/mission/playbook/save|list|apply`。

## 估算校准（`mission_calibration`）
- `after_mission_events` 在 `mission.completed` 事件后记录样本 `{ minutes, tokens, costUsd, attempts }`（每桶保留最近 200 条，桶=pipeline）。
- `calibration_summary` 输出 `n / p50Min / p80Min / p50Tokens / retryRate`。
- API：`/mission/calibration/list`。

## 尚未接入（诚实记录）
- 前端尚未提供触发器/Playbook/校准页面（API 与内核已可用）。
- 项目画像 `.agent/profile.yaml` 探测、经验自动晋升、信任度降档建议尚未接入；复用现有 `forge-knowledge` 知识层做后续整合。
- 自动触发器执行器（CI/issue/cron 事件源）未接外部系统，当前仅手动 `trigger/fire`。

## 验证
- `cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml` → **mission 38 passed**（新增 W7 集成测试）
- `cargo test -p forge-store` → **24 passed**（迁移 0029 注册）
