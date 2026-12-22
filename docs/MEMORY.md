# 项目记忆（Memory Center）

Forge 的「记忆」页（侧栏「记忆」，`nav = knowledge`，组件 `KnowledgeView`）把注入模型上下文的三层长期记忆放到同一个视图里：**仓库规则（只读）**、**项目知识（手动）**、**自动经验（自学习）**。三者不是一回事，职责如下：

| 层 | 存放 | 写入方式 | 注入方式 | 管理入口 |
|---|---|---|---|---|
| 仓库规则 | 项目根目录 `AGENTS.md` / `CLAUDE.md` / `.agent/memory.md` | 人和 agent 改仓库文件（随 git 版本化） | `workspace_instruction_files`：桌面 chat / 团队 planner / 团队 worker 每次作为 required 指令注入；优先级 85/90/82 | 记忆页「仓库规则」只读展示（文件本身在仓库里改） |
| 项目知识 | SQLite `knowledge_items`（迁移 0026 扩展） | 记忆页表单（或 CLI `forge knowledge add`）；同作用域同标题再次保存会更新原条目 | `context_fragment_with_refs` 作为 `project-knowledge` 上下文项注入（chat 6 条 / team 4 条 / CLI 6·4 条）；只取 `enabled = 1` 且属于当前项目或 `project_id IS NULL` 的全局条目 | 记忆页：新建/编辑/删除/停用启用/项目↔全局切换；显示已注入次数与最近注入时间 |
| 自动经验 | SQLite `experiences`（迁移 0027 加 `policy` / `facets_json`） | 运行结束的 `complete_evolution` retro、进化中心知识提案晋升 | 同一个 `project-knowledge` 片段：`policy != muted` 且（`pinned` 或状态 `Active` / `Promoted`）、scope 与 facets 匹配当前任务；按置信度 + pinned 加成 + 相关性排序并去重；chat 6 条 / team 4 条 | 记忆页：中文状态/「固定注入」/「已停用」、置信度、出现次数、已注入次数、引用次数、最近注入；启用=固定注入、停用=静音 |

作用域规则：项目知识带 `project_id` 仅对该项目可见，`null` 为全局（所有项目共享）；经验按 `scope_json` 的 `projectId/project_id/projects/global` 过滤（`experience_in_scope`，无项目键视为全局）。

## 注入策略、Facets 与相关性排序

- **注入策略 `experiences.policy`**：`auto`（默认，跟随学习状态：`Active` / `Promoted` 注入）、`pinned`（固定注入，无视状态都会注入）、`muted`（永不注入；搜索也不返回）。学习状态（candidate→validated→active→deprecated）与注入策略解耦：
  - 记忆页点「启用」→ `/experience_status {id, status:"active"}` 同时把 policy 设为 `pinned`；
  - 点「停用」→ `status:"deprecated"` 且 policy 设为 `muted`；
  - 自动学习（`complete_evolution`）只改 status/confidence，不动 policy；
  - `/experience_policy {id, policy}` 可直接改回 `auto` 等。
- **Facets `experiences.facets_json`**：`{"when":{"agent":"builtin:general","skills":["nsh-engineer"],"paths":["apps/desktop/ui"],"keywords":["迁移"]}}`。装配时按当前 Agent id、所选 skills、任务 query 匹配（`keywords`/`paths` 要求 query 包含其一；缺失/空字段不限制）。
- **任务相关性**：`context_fragment_with_refs_for(project_id, max_items, &MemoryBriefOptions { query, agent, skills })`
  - 知识：按 query 与标题/内容的词重叠（英文词 + 中文二元组）筛选排序；没有任何匹配时回退为最近更新条目；
  - 经验：分数 = confidence +（pinned 1.0）+ 相关性×0.6 + min(occurrences,10)×0.01；按归一化 rule 去重（忽略空格/标点）；
  - 每行带 `[memory #<id8>]` 前缀；未内联的条目会在末尾提示 `… more memory entries are not inlined; call memory_search(query) …`；
  - 调用点：chat 传 prompt + agent + 选中的 skills；团队 planner 传 prompt；团队 worker 传 task.objective + skills；CLI 用默认空 query（保持最近顺序）。
- **`memory_search` / `memory_get` 工具**（`forge-tools/src/tools_memory.rs`，加入 `TOOL_NAMES` 与 Pi `TOOL_SCHEMAS`）：只读检索/读取当前项目（+全局）记忆；`memory_get` 支持 ≥4 字符的 id 前缀；结果返回 `[memory #id] …`，并把命中的知识/经验 id 写入 `memory.cited` 事件（每次工具调用一条）。受限 Agent（manifest 指定 tools 列表）即使没列这两个工具也会自动保留它们（`resolve_agent_tools`）。`GET /knowledge` 据此计算 `citedCount`，记忆页显示「引用 N 次」，与注入计数区分。

## 记忆手册（Playbook）与记忆园丁（Curator）

- 迁移 `0027_memory_layer` 新增 `memory_playbooks(id, project_id, revision, content, source_ids_json, created_at)`：每个项目可有多版**不可变**的编译后手册；通过 `EvolutionTargetKind::Playbook` 的 `ActiveRevisionPointer` 选择当前生效 revision。
- **确定性编译** `forge_knowledge::compile_playbook(experiences)`：过滤 `experience_is_injected` → 按 observation kind/关键词分节（读取与上下文 / 命令与工具 / 编辑与验证 / 协作与沟通 / 通用约定）→ 归一化去重 → Markdown `## 节` + `- 规则`；返回 `(content, source_ids)`。
- **`POST /memory/curate {project_id, use_model?, model?, thinkingLevel?, draft?}`**（记忆页「整理记忆」按钮）：
  - 收集当前项目可注入的经验 + 启用的知识 + 当前手册；
  - `use_model: true` 时用 `memory_curator.rs` + 共享单轮模型会话（`model_once.rs`）让模型合并重复、改写为简短指令，返回严格 JSON `{title, content}`（≤6000 字）；失败/解析不合法时回退确定性编译并返回 `model_error`；
  - `draft: {title, content}` 可直接提交外部草稿（测试/自动化用）；
  - 结果通过 `EvolutionService::create_playbook_candidate` 写成 `playbook` 候选（`status = candidate`，`generated_by = curator`），**不会直接生效**：在进化中心补实验/批准后 `promote`，才写入 `memory_playbooks` 新 revision 并切换 active pointer；`rollback` 切回上一 revision。
- **注入**：存在生效手册时，`context_brief` 在知识/经验列表之前注入 `Project memory playbook (compiled guidance, revision N)` + 手册内容；手册 `source_ids_json` 已覆盖的经验不再作为原始经验重复内联（之后新增、不在 source_ids 里的经验仍正常内联），知识仍按上面的规则内联或索引。
- 记忆页顶部新增「记忆手册 (Playbook)」卡片：显示当前 revision/content/来源经验数，`整理记忆` 按钮（testID `memory-curate`）触发 `/memory/curate`。

## 上下文预算与截断

- 每次组装的预算由 `EvolutionService::context_budget(default)` 决定（可被 `context_policy/global` 的 `max_total_tokens` 覆盖）：对话 8000、团队规划 6000、团队 Worker 7000、CLI `forge run` 8000 tokens。
- 仓库规则是 required 指令，单文件上限 8000 字符、总计 16000 字符。
- 超长 `.agent/memory.md`（`mode = index_recent`）：按 `- ` 条目解析（保留 `##` 章节），注入 **全量索引摘要**（每条一行：序号 + 章节 + 去掉日期前缀/「来源：」后的前 36 字）+ **最近若干条完整条目**（按剩余额度从最新往前取，至少 1 条），并提示模型旧条目没有内联：需要时用 `read_file` 读 `.agent/memory.md`（配合 offset/limit）或 `@.agent/memory.md` 引用。索引过长时自动缩短每条摘要宽度（36→28→20→14 字），仍放不下则截断并注明剩余条数。
- 其他规则文件超长时（`mode = head_tail`）保留开头 30% 与最新末尾 70%，中间用 `…（中间省略约 N 字符，保留开头与最新内容）…` 标记；没有 `- ` 条目的 `.agent/memory.md` 也回退到该策略。
- 记忆页仓库规则卡片显示 `注入字数 / 总字数`：`index_recent` 显示「索引 + 最近 N 条」与说明，`head_tail` 显示「已截断」；点「查看注入内容」可看到实际发给模型的文本。
- `project-knowledge`（知识与经验）优先级 72（chat/CLI）/ 65（团队），高于普通 Skill（60/70），避免在有 `CLAUDE.md` + `.agent/memory.md` 的项目里被挤掉。

## 注入可见性（`context.manifest` 事件）

每次组装 prompt 后，`ContextArtifact`（`forge-context`）除了 `manifest`（已选条目 `kind,id,tokens`）还会返回 `dropped`（因预算未入选的条目）。对话 / 团队规划 / 团队 Worker / CLI run 会把 `{source, budget, usedTokens, items, dropped}` 写入 `context.manifest` 事件；记忆页「最近一次上下文注入」展示预算用量、入选条目与被丢弃条目，让“写的知识到底进没进 prompt”一眼可见。

## 记录使用

- 仅当 `project-knowledge` 条目真正被预算选中进入 prompt（出现在 `context.manifest.items`）时，调用 `KnowledgeService::record_applied_memory(run_id, project_id, experience_ids, knowledge_ids)`：更新经验 `last_applied_at`、知识条目 `applied_count/last_applied_at`，并追加一条 `evolution.applied` 事件（payload 含 `experienceIds` 与 `knowledgeIds`）；被预算丢弃的条目不计数。
- 经验反馈（`complete_evolution`）：对带 `observation_kind` 的经验按该浪费是否在本运行复发归因（成功且未复发 +0.05；失败且复发 -0.15；其余不变），无该字段沿用整次运行成败；置信度 ≤ 0.25 自动 deprecated。
- 「沉淀为知识」(`/knowledge/from_experience`) 调用 `EvolutionService::create_knowledge_candidate` 生成 `candidate` 知识提案，需在进化中心审批/补充实验证据后才会写入 `knowledge_items`。

## ui-native 路由（`ext/ui-native/src/memory.rs`）

| 路由 | 作用 |
|---|---|
| `GET /knowledge { project_id? }` | 返回 `{ items, experiences, instructions, lastManifest, playbook }`；items 含 `enabled/appliedCount/lastAppliedAt/citedCount`；experiences 按项目过滤并含 `appliedCount/citedCount/policy/injected/scope/confidence/lastAppliedAt`；instructions 含 `totalChars/injectedChars/truncated/mode/indexedEntries/recentEntries/injectedContent`（mode: `full` / `head_tail` / `index_recent`）；playbook 为 `{revision, content, sourceIds, updatedAt}` 或 null |
| `/knowledge_add { project_id?, kind, title, content }` | 新增知识；同作用域同标题覆盖更新 |
| `/knowledge_update { id, project_id?, kind, title, content }` | 编辑内容/类型/作用域（`project_id` 缺省或 null 表示全局） |
| `/knowledge_delete { id }` | 删除知识 |
| `/knowledge_toggle { id, enabled }` | 停用/启用（停用不删除，不参与注入） |
| `/experience_status { id, status: active|deprecated }` | 启用/停用经验 |
| `/knowledge/from_experience { experience_id, project_id? }` | 生成知识候选提案（进化中心） |
| `/experience_policy { id, policy: auto\|pinned\|muted }` | 直接修改经验注入策略 |
| `/memory/curate { project_id, use_model?, draft? }` | 生成 playbook 候选（确定性编译 / 模型整理 / 外部草稿），返回 `{proposal, used_model, model_error}` |

## 存储（迁移 0026）

迁移 0026：`knowledge_items` 增加 `enabled INTEGER NOT NULL DEFAULT 1`、`applied_count INTEGER NOT NULL DEFAULT 0`、`last_applied_at INTEGER`。迁移 0027：`experiences` 增加 `policy`/`facets_json`，新建 `memory_playbooks` 表。`Storage` 新方法：`get_knowledge`、`update_knowledge_item`、`delete_knowledge`、`set_knowledge_enabled`、`mark_knowledge_applied`、`list_enabled_knowledge`、`latest_event_by_type`、`set_experience_policy`、`set_experience_facets`、`insert_playbook_revision`、`get_playbook_revision`、`latest_playbook_revision`、`latest_active_revision_for_target`。

## CLI

- `forge knowledge add|list|effectiveness`（effectiveness 输出经验的应用次数与置信度）。
- `forge experience list|approve <id>|reject <id>`。

## 测试

- `crates/forge-knowledge/src/lib_tests.rs`：知识去重/编辑/删除/启停、`context_fragment_with_refs`、应用计数与事件。
- `apps/desktop/ui/ext/ui-native/src/memory_tests.rs`、`lib_tests.rs`：记忆路由全流程、清单事件、仓库规则首尾截断。
- `apps/desktop/ui/tests/ui/knowledge.test.tsx`：记忆页三层渲染、上下文注入卡片、知识增删改启停、经验启停与沉淀为知识。
