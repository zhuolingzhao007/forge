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
reject|rollback|active|promotions|effectiveness|send_to_lab|experiment/create|sample|samples|compare|insights/analyze|insights/apply`。

## AI 历史任务分析（进化中心 → AI 分析历史任务）

- **数据来源**：`observability::collect_runs`（最近 N 次运行：耗时、模型请求、token/缓存命中、成本、工具调用/失败、重复读文件/重复命令、编辑冲突、验证结果）、最近 Mission 执行（`MissionService::load_state`：任务状态分布、attempt 失败次数与失败原因、验证 passed/failed/skipped、findings/triage、等待人工的门禁）、以及已聚合的改进机会（`list_opportunities` 按 observation_kind 汇总）。
- **路由**：`/evolution/insights/analyze { limit?, projectId?, model?, thinkingLevel? }` 把上述数据压缩为 JSON（截断至 36k 字符）交给 `model_once` 单次无工具会话（模型取 `ui-settings.json` 的 `model`，回退首个已配置模型；thinking 取设置），返回结构化 `{ summary, findings: [{ area, priority, title, evidence, suggestion, targetKind, targetId?, rule?, config? }], analyzed }`；`/evolution/insights/apply { findings, projectId? }` 把选中的建议转成**待审候选提案**（`knowledge` / `skill` / `context_policy` / `workflow` / `agent` / `team`，按 target 类型调用既有 `create_*_candidate`，context_policy 预算 clamp 到 3000–6000，workflow 配置经 `workflow_policy_from_config` 归一化，重复建议/同名提案自动跳过）。
- **人工审批**：AI 分析只生成 `candidate` 提案，不自动晋升；采纳仍走既有审阅/晋升/回滚流程，且 AI 提示词明确禁止放宽审批、沙箱、权限或绕过 ToolGateway。UI 在进化中心顶部显示分析摘要、建议卡片（优先级/领域/证据/建议/将生成的提案类型）与「生成待审提案」「全部生成待审提案」按钮。

## L1–L5 全层级正向反馈闭环（2026-12-24 升级）

进化中心位于 **设置 → 进化中心**（左侧栏不再单挂入口；底部「设置 / MCP」可直达 MCP 服务器管理）。
页面按 **L1–L5 五个进化层级**组织，每层卡片标明「改什么、真实生效位置、怎么验证」，点击层级卡筛选下方提案。

### 各层实际改什么、生效位置与验证方式

| 层级 | 目标类型（target_kind） | 真实生效位置（消费者） | 验证与门禁 |
| --- | --- | --- | --- |
| **L1 经验 / 知识 / Playbook** | `knowledge`、`playbook` | `context_brief` 注入到下一轮对话与团队 planner/worker；Knowledge 默认 `project_id` 项目级 scope（可显式选全局），相同规则去重 | 真实回放对照 / 采纳后「实际注入运行」数与观测率对比，可一键回滚 |
| **L2 技能 / SOP / 上下文策略** | `skill`、`workflow`、`context_policy` | Skill 按阶段/Agent 注入（显式 `phases` 优先于 `phases=[]` 通配，`default_chat_skill_ids` 按 id 去重）；`workflow.pipeline` 为新建 Mission 默认流程模板、`workflow.min_verify_level` 作用于合并前验证（只升不降）；`context_policy.max_total_tokens` 作用于 `context_budget` | 详情卡「运行真实回放对照」：隔离 fixture 跑真实 Pi 会话 + 独立 `check.py` 写样本并 `compare_experiment` |
| **L3 Agent / 模型路由 / 团队拓扑** | `agent`、`provider`、`team` | `agent` 晋升调 `AgentRegistry.activate_revision` 激活候选 `AgentRevision`（mutation 支持 `instructions`、`skills`、`tools`（`set_tools`）、`model_policy`、`context_policy`）；`provider.preferred_model` 在未显式指定模型且属于已配置模型列表时作为默认模型偏好 | 真实回放对照；`set_tools` 与 `model_policy` 已有激活单测 |
| **L4 工具 / 运行时参数** | `tool`、`runtime_component` | `tool.max_read_chars`（2k–32k）与 `default_command_timeout_secs`（10–300s）作用于所有会话 `ToolGateway`；`runtime_component.max_concurrency` 收紧新建 Mission `maxAgents` 与 CLI `WorkerPool` 并发 | 只读非安全参数并 clamp；严禁改动 `WritePolicy` / `SandboxTier` / 审批 / 凭据（有单测覆盖） |
| **L5 自举代码改造（Forge 更新 Forge）** | 任意带 `proposed_change.code_patch` 的提案（`target_kind = runtime_component`，`target_id = forge`） | `VirtualWorkspace` 隔离层应用补丁 → 物化到独立 slot → macOS Seatbelt 沙箱离线编译 `forge` → `LabHarness` + 独立检查脚本跑 baseline vs candidate → 人工确认后 `LabService::promote_bundle` 切 bundle 指针 | 见下文「L5 自举代码闭环」 |

> `workflow`、`tool`、`provider`、`runtime_component` 已接入真实消费者，UI 不再显示「仅记录，暂不改变运行」。
> `code_patch` 提案在普通 `/evolution/promote` 中被硬拦截，必须走沙箱构建与 `promote_bundle` 激活。

### 自动观测 → 提案 → 采纳 → 反馈闭环

- **自动观测（去重幂等）**：桌面单聊 `chat_run.rs`、CLI `forge run` 与 Mission 任务结束（`mission/runner.rs::observe_terminal_attempt`）统一调用 `observe_run` 或 `observe_mission_attempt`（稳定 `run_id = mission:<id>:attempt:<id>` + `(run_id, subject_key, kind)` 指纹去重，重复采集不会翻倍计数）。
- **自动起草**：`ui-settings.json` 的 `autoEvolve`（默认开启，进化中心可关）在运行后后台触发 `auto_propose`（`draft_proposals_with_model` 用 LLM 读真实证据起草，失败回退带真实样本证据的规则起草）。
- **去重与冷却（不再永久封禁）**：仅对 `proposed/candidate/experimenting/eligible/awaiting_approval` 活跃提案去重；`rejected` / `inconclusive` / 回滚的 `auto_key` 在 24h 冷却期后或出现新增观测（`occurrence_count` 超过被拒时记录值）可再次提案。`auto_propose` 返回 `skip_reasons`（`active_proposal` / `cooldown` / `below_threshold` / `batch_limit`）并在 UI 摘要说明跳过原因。
- **晋升与回滚安全护栏**：普通提案仍需人工确认（可预填可编辑的 override reason）；知识晋升区分项目/全局；回滚恢复备份技能、停用派生知识或切回上一个激活修订。所有改动均不绕过 `ToolGateway` 审批与沙箱。

### L5 自举代码闭环（Forge 更新 Forge）

1. **生成真实补丁**：在「Forge 更新 Forge（代码级自举工作台）」输入需求，可指定源码文件或留空让模型从 `git ls-files` 挑选。后端先读真实源码全文与 BLAKE3，再让模型产出完整替换文件内容（`code_patch.files: [{path, content}]`），避免上下文 diff 错位。
2. **严格路径校验**：拒绝绝对路径、`..`、隐藏目录、`.git`、`migrations/`、`target/`、`Cargo.toml`/`Cargo.lock`、凭据与 `.env*`；只允许 `crates/**/*.rs`、`apps/cli/**/*.rs`、`runtime/pi/src/*.{ts,tsx}`、`apps/desktop/ui/src/*.{ts,tsx}` 与 `ext/ui-native/src/**/*.rs`。安全敏感文件（gateway/approval/sandbox/auth 等）在 UI 标记提醒。
3. **隔离应用**：补丁只写 `VirtualWorkspace` 隔离层并 `materialize` 到 `<data_dir>/evolution-code-build/...-slot`，**绝不写入用户实时工作区**。应用前若提供了 `expected_blake3` 会核对工作区基线未漂移。
4. **Seatbelt 沙箱编译**：`LabService::build_candidate` 在 macOS Seatbelt（`allow_network=false`、`--offline`）中编译，使用 slot 内隔离可写 `CARGO_HOME`（用户 registry 软链只读）与 slot 内 `CARGO_TARGET_DIR`，禁用外部 `RUSTC_WRAPPER`。基线二进制按基线 `snapshot_id` 编译一次后永久缓存复用（`evolution-baselines/`），候选在固定编译槽增量重编。
5. **真实对照评测**：`BinaryContractSubject` 分别运行基线与候选二进制的 `--help` / `doctor` / `snapshot` 并产出绑定二进制 BLAKE3 的报告，由独立目录中的 `check.py` 验收（`LabHarness.evaluate` → `record_sample` → `compare_experiment`）。零质量回归但未达默认 5% 提速阈值时转 `RequireHumanReview`（不会误拒好规则）。也可选跑真实 LLM 编程任务回放（`BinaryAgentReplaySubject` 调 `<binary> run` 消耗模型 token，结果单独标记）。
6. **桌面 UI 构建与打包（nsh build）**：候选 CLI 沙箱编译通过后，`LabService::build_candidate_desktop_ui` 在同一 slot 内用 `nsh build`（Seatbelt 沙箱、离线、`~/.nsh` 与 `~/Library/Caches/nsh` 只读）把候选桌面 UI 编译为 QuickJS 字节码（`bundle.nshc` / `bundle.js` / `app.json` + assets）；失败则整次 build-eval 失败（TSX 编译门禁）。`create_runtime_bundle` 把 UI 构建产物与补丁修改的 `apps/desktop/ui/**` 源文件复制进 bundle 自有目录 `<data_dir>/evolution-ui-bundles/<bundle_id>/`，manifest 增加 `desktop_ui: { built, out_artifacts, files: [{path, blake3, bundle_path}], hot_update: true }`。
7. **打包、人工激活与回滚**：沙箱构建成功且 BLAKE3 匹配后打包为 `candidate` 状态的 `RuntimeBundle`；用户在卡片上审阅 diff、构建日志与对照结果后两段确认激活（`promote_code_bundle` 校验 `approved_by`、最近构建成功，若有回归或未评测需非空 override reason）。回滚调用 `rollback_bundle` 切回 `previous_revision`。

**激活生效时机（诚实约定）**：
- **新启动的 `forge` CLI 进程**：`apps/cli/src/self_boot.rs` 在启动时读取 `active_bundle("forge", "global", "*")` 的二进制路径并核对 BLAKE3，匹配且非当前 exe 时 `exec` 切换到激活二进制（可用 `FORGE_NO_BUNDLE_REEXEC=1` 关闭）；`default_runtime_dir` 同样优先读激活 bundle 的 `pi_runtime_dist`。
- **新创建的 Pi agent 会话**：桌面 `shared_runtime` 检测激活 bundle 的 `pi_runtime_dist` 路径变化，自动为新会话创建使用新 runtime 的 `PiRuntime`（旧会话所在 runtime 保留至跑完，不会被杀）。
- **桌面 UI 热更新**：`promote_bundle` / `rollback_bundle` 调 `evolution::desktop_ui` 把 bundle 携带的 `apps/desktop/ui/**` 源文件写入实时桌面应用目录（写入前把旧文件备份到 `<data_dir>/evolution-ui-backups/<bundle_id>/`，并写 `evolution-ui-active.json` 标记；只允许 `apps/desktop/ui/` 下的源码且逐个核对 BLAKE3）。正在运行的 `nsh run` 开发服务器监听该目录：TSX 改动自动重建 `App.tsx` 并推送到宿主**原地热重载**（不重启宿主）；`ext/ui-native` Rust 改动由 dev server 自动重建宿主并重启应用。回滚按备份还原/移除新增文件，dev server 再热重载回旧界面。
- **当前桌面宿主进程中的 Rust 核心**：运行中的机器码无法热替换（bundle 热更新的是 UI 源文件与 dev server 重建），宿主进程自身的 Rust 变更仍需重启宿主后生效。

## 项目绑定与作用域规则

进化中心按「项目」绑定经验与可项目化的策略，Forge 自身运行时策略保持全局：

- **观测与机会（Opportunities）**：`aggregate_opportunities` 按 `(project_id, observation_kind, fingerprint)` 分组（迁移 `0033` 给 `improvement_opportunities` 增加 `project_id`；项目运行经 `runs.project_id` 解析，Mission 观测读 `context.project_id`）。同一浪费信号在不同项目分别计数与累计置信度；`auto_propose` 按项目维度去重/冷却，A 项目的活跃提案不会封死 B 项目。
- **AI 分析历史任务**：默认分析「本项目」（只汇总当前项目的运行与 Mission，观测摘要也只统计本项目机会），可切换「全部项目」。模型为每条建议标注 `scope`（`project` / `global`），卡片上可逐条切换后再生成待审提案；`team` 目标固定全局。
- **列表视图**：顶部「进化作用域」支持「当前项目」/「全部项目」。项目视图展示本项目的观测机会，并在提案/生效指针/晋升记录中同时显示**本项目 + 全局**项（隐藏其他项目的提案），每张卡片带作用域徽标。
- **各目标类型的作用域与生效消费者**：
  - `knowledge`：写入 experience `scope.projectId`（或 `"global"`），记忆简报 `experience_in_scope` 按当前项目过滤。
  - `skill`：项目级晋升写入 `<data_dir>/project_skills/<project_id>/<skill_id>` overlay（独立历史与回滚备份），`load_registry_for_project` 按「内置 → 全局 overlay → 项目 overlay」合并，应用于桌面单聊与 `/run` 技能校验、CLI `build_context`。
  - `context_policy`：`context_budget_for_project` 先读项目指针再读全局再回退默认（范围 1500–32000 不变），桌面 `chat_run` 与 CLI `run` 均已接入。
  - `workflow`：晋升写项目 scope 指针，`workflow_policy_for_project` 已按项目覆盖全局（Mission 创建与 runner 已接入）。
  - `agent`：晋升只移动项目 scope 的 active pointer（不改全局 AgentDefinition），`agent_revision_for_project` 在 `/run` 解析时先取项目指针修订再回退全局修订；回滚只恢复项目指针。
  - `tool` / `provider` / `runtime_component` / `team` / `playbook` / `code_patch` bundle：固定全局作用域，UI 不显示项目选择器。
- **效果度量与回滚**：`effectiveness_for_project` 只统计该项目运行与事件的注入/前后发生率（全局晋升也会计入本项目效果，但分母只取本项目运行）；`/evolution/rollback` 按目标指针精确回滚项目或全局版本，不串作用域。
