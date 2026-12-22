# 项目记忆（Memory Center）

Forge 的「记忆」页（侧栏「记忆」，`nav = knowledge`，组件 `KnowledgeView`）把注入模型上下文的三层长期记忆放到同一个视图里：**仓库规则（只读）**、**项目知识（手动）**、**自动经验（自学习）**。三者不是一回事，职责如下：

| 层 | 存放 | 写入方式 | 注入方式 | 管理入口 |
|---|---|---|---|---|
| 仓库规则 | 项目根目录 `AGENTS.md` / `CLAUDE.md` / `.agent/memory.md` | 人和 agent 改仓库文件（随 git 版本化） | `workspace_instruction_files`：桌面 chat / 团队 planner / 团队 worker 每次作为 required 指令注入；优先级 85/90/82 | 记忆页「仓库规则」只读展示（文件本身在仓库里改） |
| 项目知识 | SQLite `knowledge_items`（迁移 0026 扩展） | 记忆页表单（或 CLI `forge knowledge add`）；同作用域同标题再次保存会更新原条目 | `context_fragment_with_refs` 作为 `project-knowledge` 上下文项注入（chat 6 条 / team 4 条 / CLI 6·4 条）；只取 `enabled = 1` 且属于当前项目或 `project_id IS NULL` 的全局条目 | 记忆页：新建/编辑/删除/停用启用/项目↔全局切换；显示已注入次数与最近注入时间 |
| 自动经验 | SQLite `experiences` | 运行结束的 `complete_evolution` retro、进化中心知识提案晋升 | 同一个 `project-knowledge` 片段，只注入 `Active` / `Promoted` 且 scope 匹配当前项目的经验；chat 6 条 / team 4 条 | 记忆页：中文状态、置信度、出现次数、已注入次数、最近注入；启用/停用；「沉淀为知识」生成进化中心候选；也可在进化中心/CLI `forge experience` 管理 |

作用域规则：项目知识带 `project_id` 仅对该项目可见，`null` 为全局（所有项目共享）；经验按 `scope_json` 的 `projectId/project_id/projects/global` 过滤（`experience_in_scope`，无项目键视为全局）。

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
| `GET /knowledge { project_id? }` | 返回 `{ items, experiences, instructions, lastManifest }`；items 含 `enabled/appliedCount/lastAppliedAt`；experiences 按项目过滤并含 `appliedCount/scope/confidence/lastAppliedAt`；instructions 含 `totalChars/injectedChars/truncated/mode/indexedEntries/recentEntries/injectedContent`（mode: `full` / `head_tail` / `index_recent`） |
| `/knowledge_add { project_id?, kind, title, content }` | 新增知识；同作用域同标题覆盖更新 |
| `/knowledge_update { id, project_id?, kind, title, content }` | 编辑内容/类型/作用域（`project_id` 缺省或 null 表示全局） |
| `/knowledge_delete { id }` | 删除知识 |
| `/knowledge_toggle { id, enabled }` | 停用/启用（停用不删除，不参与注入） |
| `/experience_status { id, status: active|deprecated }` | 启用/停用经验 |
| `/knowledge/from_experience { experience_id, project_id? }` | 生成知识候选提案（进化中心） |

## 存储（迁移 0026）

`knowledge_items` 增加 `enabled INTEGER NOT NULL DEFAULT 1`、`applied_count INTEGER NOT NULL DEFAULT 0`、`last_applied_at INTEGER`。`Storage` 新方法：`get_knowledge`、`update_knowledge_item`、`delete_knowledge`、`set_knowledge_enabled`、`mark_knowledge_applied`、`list_enabled_knowledge`、`latest_event_by_type`。

## CLI

- `forge knowledge add|list|effectiveness`（effectiveness 输出经验的应用次数与置信度）。
- `forge experience list|approve <id>|reject <id>`。

## 测试

- `crates/forge-knowledge/src/lib_tests.rs`：知识去重/编辑/删除/启停、`context_fragment_with_refs`、应用计数与事件。
- `apps/desktop/ui/ext/ui-native/src/memory_tests.rs`、`lib_tests.rs`：记忆路由全流程、清单事件、仓库规则首尾截断。
- `apps/desktop/ui/tests/ui/knowledge.test.tsx`：记忆页三层渲染、上下文注入卡片、知识增删改启停、经验启停与沉淀为知识。
