# 进化中心（Evolution Center）

Forge 的本地自我改进闭环：运行产生观测 → 机会聚合 → 候选提案 → 实验验证 →
人工批准 → 激活生效 → 效果度量 / 回滚。Rust 拥有全部状态与策略，桌面 UI
（`EvolutionView`）与 CLI（`forge evolution ...`）通过同一 `EvolutionService`
操作。

## 数据流

```
run 结束
  ├─ complete_evolution (forge-knowledge)：retro 候选经验、按观测类型归因反馈、自动晋升记录
  ├─ ObservationService.collect_run：确定性 detectors → observations（附 execution manifest 归因）
  └─ EvolutionService.aggregate_opportunities → auto_propose（确定性规则起草，仍需人工批准）
      ：observations → improvement_opportunities → improvement proposals

Evolution Center
  ├─ scan / auto：open opportunities → ProposalDraft（规则或 LLM 规划者）→ evolution_proposals
  ├─ experiment：create → sample → compare（PromotionPolicy）→ 候选状态 eligible / awaiting_approval / rejected
  ├─ promote：证据门禁（见下）→ active revision pointer + promotions（快照 evidence_json）
  ├─ rollback：恢复上一 active revision pointer / overlay / 废弃 experience
  └─ effectiveness：晋升前后观测每运行次数对比；变差且生效后运行 ≥2 次提示回滚
```

## 观测（detectors）

`crates/forge-application/src/observations.rs` 的默认 detector：

| kind | 来源 |
|---|---|
| `repeated_file_read` / `repeated_command` / `repeated_diagnostic` | 可观测性 waste findings + 失败工具调用 |
| `resource_wait` / `excessive_context` / `excessive_model_requests` | run report / waste findings |
| `user_rejected_change` | 工具结果含 `APPROVAL_DENIED` / `PERMISSION_DENIED` |
| `failed_correction` | 工具结果含 `EDIT_CONFLICT` |
| `regression` | 验证结果同一级别先 `passed` 后 `failed|blocked` |
| `successful_strategy` | Completed + 成功写入 + 验证通过（低严重度正向信号） |

`collect_run` 会把 execution manifest 摘要写入 `observations.agent_genome`
（agent revision、model、skills、knowledge、fingerprint），供后续按配置维度归因。

## 候选提案

- 目标类型：`knowledge | skill | agent | team | tool | provider | workflow |
  context_policy | runtime_component`。
- 确定性规则的目标映射使用 `default_target_for_kind` 的可执行子集：
  `context_policy`（收紧全局预算 `max_total_tokens`）、`skill`（策略/纠正类
  kind，如 `successful_strategy` / `user_rejected_change`）、其余落到 `knowledge`。
- LLM 规划者（桌面「模型提炼」开关）：`/evolution/draft_inputs` 返回分组与证据；
  `evolution_ai.rs` 用无工具单轮会话产出 `ProposalDraft` JSON；非法/缺失草稿回退
  确定性规则。CLI 可用 `forge evolution draft-inputs` + `forge evolution auto
  --drafts FILE`。
- 草稿校验：标题/规则/假设/内容长度上限、skill id 字符集、目标类型解析、
  agent/team mutation 由候选创建方法校验；不提供扩权类 mutation。
- 去重：提案 `proposed_change.auto_key = observation_kind`，同一 kind 不会重复自动提案。

## 晋升证据门禁

`promote` / `promote_with_override`（CLI `--force --reason`，UI「跳过验证并晋升」）：

- `rejected` / `inconclusive` 提案不可晋升。
- 只有候选状态为 `eligible` / `awaiting_approval` 且存在 `status = evaluated` 的
  实验时才视为已验证；`awaiting_approval` 仍需显式 `approved_by`。
- 未验证晋升返回 `PROPOSAL_NOT_VALIDATED`，必须 `force` + 非空 `override_reason`。
- 晋升记录写入 `promotions.evidence_json`（实验 id、样本数、指纹、observation
  kind 或 `{"override": true, "reason": ...}`）与 `override_reason`（迁移 0025）。

## 效果度量

`EvolutionService::effectiveness`（`/evolution/effectiveness`，UI「晋升效果」）：

- 按晋升时间把 run 与目标 observation kind 的观测分成 before / after；
- 计算 `occurrences / runs` 变化百分比：≤ -20% 判定 `improved`，≥ +20% 判定
  `regressed`，生效后运行不足 2 次或缺少关联 kind 时 `no_data`；
- `regressed` 且未回滚时 `rollback_recommended = true`，UI / 输出提示回滚；
- knowledge 目标附带注入次数、置信度、状态。

## 经验注入与反馈

- `context_fragment_with_ids` 只注入与当前项目 scope 匹配的经验（`projectId` /
  `project_id` / `projects` / `global`；无项目键视为跨项目经验），修复跨项目泄漏。
- retro 自动把 candidate → validated（≥3 次）→ active（≥5 次）时，同时写入
  knowledge active revision pointer 与 promotion 记录（`approved_by = auto:retro`），
  进化中心可见且可回滚。
- 带 `observation_kind` scope 的经验按“该浪费是否在本运行复发”归因：成功且未复发
  +0.05，失败且复发 -0.15，其余情况不调整；无该字段的经验沿用整次运行成败。

## 配置目标的运行时消费者

- `context_policy/global`：晋升后的 `max_total_tokens`（1500–32000）通过
  `EvolutionService::context_budget` 作用于桌面 chat / 团队 planner / 团队 worker
  与 CLI `forge run` 的上下文组装预算。
- `workflow | tool | provider | runtime_component` 目前是**记录型批准配置**，仅
  通过 `active_config` / CLI `active-config` 读取，尚无运行时消费者；不要把它们
  当成已改变行为。

## Evolution → Lab

`EvolutionService::send_to_lab(proposal_id, workspace)`（`/evolution/send_to_lab`，
UI「送入实验室」）把工作区捕获为 Fabric 快照并 fork 一个 Lab candidate，在提案的
`proposed_change` 写入 `lab_candidate_id` / `lab_snapshot_id`，后续在「实验室」里
编辑候选层、构建、打包和 harness 评测。

## 命令

```
forge evolution scan|auto|draft-inputs|effectiveness|opportunities|proposals
forge evolution promote <proposal-id> [--approved-by NAME] [--force --reason TEXT]
forge evolution rollback --target-kind KIND --target-id ID [--approved-by NAME]
forge evolution experiment create|sample|compare
forge evolution active|active-config|promotions
```

UI 路由：`/evolution/opportunities|scan|draft_inputs|auto_evolve|proposals|promote|
reject|rollback|active|promotions|effectiveness|send_to_lab|experiment/create|sample|samples|compare`。
