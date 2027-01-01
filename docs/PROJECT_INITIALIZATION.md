# Forge 项目初始化与代码图

2026-12-28。本文记录五阶段实现、取舍和验收。基线为 `d0e6b83`，对照实验使用该版本导出的工程与独立临时数据库。实际交互见[桌面契约](NSH_UI.md)，分层见[架构图](ARCHITECTURE.md)。

## 1. 第一次打开工程

打开文件夹、选择最近项目、从历史对话或团队任务切换，以及应用重启恢复都会激活所选项目。新对话显示概览。已有对话可以点输入框下方的项目名 →「项目初始化」。识别和建图在本机后台进行，期间可以提问。全局引导负责供应商和模型设置。[选择项目](../apps/desktop/ui/src/state/settings.ts) · [项目状态](../apps/desktop/ui/src/state/project.ts) · [面板](../apps/desktop/ui/src/components/project/ProjectDialog.tsx)

| 入口 | 用户可以核对的结果 |
| --- | --- |
| 新对话卡片 | 查看模块、规则数、命令和图进度。空目录可点「描述要创建的项目」。写入第一份清单或源码后自动刷新。收起只影响卡片展示。 |
| 项目结构 | 模块路径和清单可追溯。可选全部模块、根模块或手动填写工程内的相对目录，控制命令候选、上下文摘要与 AI 解读范围。代码图仍按已登记根目录维护。 |
| 开发环境 | 查看命令、工作目录、来源和缺少的工具。发现命令、找到可执行程序和实际验证结果分开显示。「验证」页按当前生效的配置和级别执行。需要固化跨模块命令时编辑 TOML 草稿并预览。 |
| 代码图 | 查看首建进度、实际引擎、版本、覆盖数、跳过数及最近变更。提供暂停、继续、重建和搜索。符号详情及影响分析携带原选择和图版本。 |
| 项目规则 | 查看规则来源，编辑草稿，保存到项目知识，或预览追加到 `AGENTS.md` 的差异。同一工程内相同标题的知识条目原地更新。 |
| 目录失效 | 用「重新定位」选择移动后的原目录。相同路径出现新目录时，「作为新项目打开」经过确认创建独立身份。未结束的运行或活跃、暂停的 Mission 会阻止切换绑定。 |

### 第一条任务能得到什么

输入「检查 `calculate_total` 的实现及关联测试」时，Chat 和 Mission 复用当前工程概览、适用规则、已确认的知识和按标识符定位的定义、引用、测试路径。首轮最多选三个显式代码名、下划线名或混合大小写标识符。同名结果有歧义时可用 `@路径:行号#名称` 选择。只有自然语言描述时，模型还可以调用获准的代码图和文本搜索工具。实际保留和舍弃的上下文条目可在「设置 → 项目记忆」的最近一次注入记录中核对。[Chat](../apps/desktop/ui/ext/ui-native/src/chat_run.rs) · [Mission](../crates/forge-mission-runner/src/context.rs) · [上下文清单](../apps/desktop/ui/ext/ui-native/src/memory.rs)

## 2. 从入口到持久化

~~~mermaid
flowchart TD
    UI[项目选择器与项目卡片] --> Bridge[ui-native / project.rs]
    Bridge --> App[Forge / workspaces]
    App --> S[(forge.db)]
    App --> D[模块发现、预检、验证计划]
    App --> W[按工程运行的准备线程]
    W -->|进度与变更提示| UI
    Q[代码图、提及、Chat、Mission、验证] --> G[CodeGraphProvider]
    G --> I[(内置 graph.db)]
    G --> O[隔离工作区实时文件与匹配的符号]
    G --> E[外部 CodeGraph 公开命令]
    W --> I
    W --> E
~~~

| 边界 | 规则与实现 |
| --- | --- |
| 工程身份与恢复 | `Storage::register_project` 用同一写事务核对并返回实际记录。`0036` 记录目录与 `.git` 身份，历史记录首次通过校验后补录。Unix 使用设备、inode 与可用的创建时间。分支切换沿用原 ID，各 worktree 独立。重新定位要求原身份匹配，复制或跨卷移动可作为新项目打开。替换后保留旧历史和原路径。Context Mode 的来源与分片在绑定事务中随原工程迁移，替代工程从独立作用域开始。 [登记与绑定](../crates/forge-store/src/projects.rs) |
| 项目准备 | `discover_components` 解析 Cargo 和 npm 工作区，补充扫描子模块清单与规则。`preflight` 检查配置、引用和工具，`VerificationEngine::plan` 提供候选计划，NSH 补充 `nsh check` 和 `nsh test`。可选配置缺失时使用默认发现，配置损坏时展示原因。 [发现](../crates/forge-application/src/workspaces/discovery.rs) |
| 任务和通知 | `/project/prepare` 接受 `start`、`check`、`pause`、`resume`、`rebuild`、`externalInit`。同时激活复用同一准备线程，显式重建和初始化在合并检查请求时保留。`/sync/wait` 提示变更，`/project/status` 拉取状态。选择序号、项目 ID、根路径、作业代次和图版本抵御迟到响应。重连按宿主 epoch 重建基线。 [协议](../crates/forge-protocol/src/project.rs) · [工作线程](../crates/forge-application/src/workspaces/worker.rs) |
| 共享查询 | `Forge::workspace_graph` 按登记身份选引擎。长对话沿用同一工作区，后续查询跟随切换和降级。缓存优先保留最近四个项目，有活跃对话、建图或 slot 时延后淘汰。搜索优先精确名，再匹配忽略 ASCII 大小写的字面子串。路径、稳定键、签名与行号用于重定位同名定义。 [Provider](../crates/forge-application/src/workspaces/provider.rs) · [查询](../crates/forge-codegraph/src/indexed/query.rs) |
| 增量与校准 | Git 枚举跟踪文件及未忽略的新文件，普通目录按忽略规则遍历，跳过链接和构建目录。文件监听按约 80 ms 合并，最长一批约 300 ms。切分支、父级 Git 忽略规则、工作树索引、监听漏报提示、重开及手动检查触发核对。工具编辑、撤销与部分合并按实际落盘路径通知。 [路径边界](../crates/forge-codegraph/src/source.rs) · [合并恢复](../crates/forge-mission-runner/src/runner/merge.rs) |
| 团队与验证 | 规划、执行、审查按实际工作区取证。隔离 slot 复用内容哈希一致的符号，新增、修改和删除以实际目录为准。新租约撤销旧视图。验证计划校验目录与租约，缓存绑定项目、路径、代次或图版本及文件状态。映射优先使用显式配置、构建清单、代码图和命名规则，覆盖不完整时扩大至全部声明目标。 [尝试](../crates/forge-mission-runner/src/runner/attempt.rs) · [验证](../crates/forge-verification/src/action_graph.rs) |

内置图通过行级语法和标识符推断关系，单文件最多 512 KiB，跳过不支持的语言、二进制和超限文件。引用可能遗漏动态分发，也可能混入同名符号。重建期间仍能查询上次发布的快照，新鲜度随结果返回。读取片段和编辑前重新核对实际文件，写入继续使用工具网关的范围、审批与内容哈希校验。

## 3. 外部 CodeGraph、架构分析与知识

默认使用内置图。选择「外部 CodeGraph」后检查所选目录的 `.codegraph/codegraph.db`。只有点「初始化」才执行 `codegraph init --yes --local-only`。适配器通过受监督进程运行 `status`、`sync`、`index`、`query` 与 `impact`，校验工程根、索引根、返回文件路径和定义位置。父仓库索引、命令不可用或服务离线时退回本地查询并复核内置图。恢复后重新检查即可切回。该路径按 `@colbymchenry/codegraph 1.6.7` 验证。[适配器](../crates/forge-application/src/workspaces/external.rs) · [CodeGraph 项目](https://github.com/colbymchenry/codegraph)

点击「AI 解读」才会发起一次模型调用。输入含模块与命令摘要、最多四段相关规则预览、一份 README 摘要及最多 50 个符号位置。返回正文附项目 ID、版本与来源路径。切换项目、变更代次或草稿后丢弃过期结果。用户审核后可存为项目知识，后续通过既有检索和上下文预算使用，`context.manifest` 记录使用情况。[材料与失效校验](../crates/forge-application/src/workspaces/analysis.rs) · [原生入口](../apps/desktop/ui/ext/ui-native/src/project.rs)

`/project/rules/preview` 生成统一差异和绑定项目、路径、原文、草稿的哈希。`/project/rules/apply` 在用户确认后加锁复核。`AGENTS.md` 保留原文并追加，`.agent/project.toml` 按编辑后的完整配置校验和替换。采用同目录临时文件发布。新文件遇到同名创建会拒绝覆盖，原文件或草稿已变更时重新预览。[写入实现](../crates/forge-application/src/workspaces/rules.rs)

## 4. SQLite 的取舍

| 方案 | 收益 | 代价 |
| --- | --- | --- |
| 同一 `forge.db` 保存全部数据 | 统一备份和事务 | 每个 Storage 使用一个互斥连接，图写入和重建会争用会话、租约和事件的写入机会 |
| **采用业务主库和每工程独立图库** | 重建与任务提交可独立重试，历史、任务和合并恢复继续使用同库事务 | 多一套可重建缓存和文件锁，需要处理路径变更与索引失效 |
| 每工程独立保存全部业务数据 | 方便单独迁移历史 | 全局任务、跨项目知识、对象回收和旧库升级增加跨库协调成本 |

默认数据目录是 `~/.forge`，桌面可通过 `FORGE_DATA_DIR` 指定。`forge.db` 保存项目、会话、任务、知识、事件和合并恢复。`projects/<projectId>/preferences.json` 保存引擎、模块、暂停和收起偏好。同目录的 `graph.db` 保存路径、内容哈希、签名、标识符和发布记录。Context Mode 的工具输出分片、主库旧索引和外部 `.codegraph/` 各有独立生命周期。

- **连接**。两份锁文件采用 `rusqlite 0.40.2`、`bundled` 与 `fallible_uint`，实际链接 SQLite 3.53.2。磁盘库回读 WAL、NORMAL 和外键设置。WAL 需要本机文件系统，每库同时只有一个写者。NORMAL 在突然断电时可能损失最近提交，实测成本见下文。[连接配置](../crates/forge-store/src/migrations.rs) · [WAL](https://sqlite.org/wal.html) · [同步级别](https://sqlite.org/pragma.html#pragma_synchronous)
- **迁移**。主库在写事务内应用迁移并登记版本。0032 使用原脚本的事务体。已知旧脚本中断时，按表、列、约束、默认值和索引核对已有结构，匹配才补齐，冲突回滚。原 0011 表继续支持旧调用方，文件哈希、符号及组件替换原子提交。[迁移登记](../crates/forge-store/src/lib.rs) · [0036](../migrations/0036_project_workspaces.sql) · [旧索引](../crates/forge-store/src/index_store.rs)
- **发布**。每工程 `graph.lock` 串行协调写者。文件读取、哈希和解析在 SQLite 写事务外完成。初建和重建每批 64 个文件写入暂存代次，最终事务核对数量并更新 `publication`。增量在一次事务中替换变更路径、引用和版本。失败重试时清理未发布批次，重新核对工作树。显式重建遇到 SQLite 确认的损坏时，将该工程的损坏图库及残留侧文件隔离到 `graph.db.corrupt-<UUID>/` 后重试一次。[图库事务](../crates/forge-codegraph/src/indexed/database.rs)
- **索引策略**。精确名走 `by_name`，较长子串在 `by_folded` 上用 `instr` 做字面匹配，短词按路径顺序取限量结果。保留 `_`、`%` 的字面语义。如大库出现明显延迟，再评估 FTS5 trigram 的空间与写入成本。[查询计划](https://sqlite.org/optoverview.html#the_like_optimization) · [FTS5](https://sqlite.org/fts5.html#the_trigram_tokenizer)

## 5. 升级前的兼容性试验

基线提交的根和原生桥锁文件均使用 `rusqlite 0.32.1` 与 `libsqlite3-sys 0.30.1`，临时程序实际链接 SQLite 3.46.0。官方记录的 WAL-reset 问题涉及多连接同时写入或检查点的罕见时序。3.51.3 起已有修复，另有回移版本。本次升级已同步两份锁文件。[官方修复说明](https://sqlite.org/releaselog/3_51_3.html) · [发生条件](https://sqlite.org/wal.html#the_wal_reset_bug)

临时副本将 `rusqlite` 更新为 0.40.2，保留 `bundled`，加入 `fallible_uint` 兼容 [恢复状态写入](../crates/forge-store/src/resume.rs) 的 `u64` 参数，实际链接 SQLite 3.53.2。存储、应用、Mission 和 Runner 共 193 项库测试通过，1 项真实沙盒构建跳过，原生桥 `cargo check` 通过。候选版本成功打开旧版本生成的临时库，4 条项目记录可读，`quick_check=ok`，外键异常 0，既有符号查询命中。该试验仅覆盖本机 macOS 和临时数据。

## 6. 原始基线与故障复现

macOS arm64，本地磁盘，Rust release，使用 `git archive d0e6b83` 导出的 633 个跟踪文件。图查询使用 `FindSymbol(open_project, limit=80)`。相同查询分别测 31 次，复用实例时已预热。时间是本地 Rust 调用耗时，不含桌面输入防抖、渲染及模型响应。

| 操作 | 中位耗时 | P95 |
| --- | ---: | ---: |
| 每次新建内置 Provider，模拟桌面搜索 | 43.525 ms | 48.872 ms |
| 同一个内置 Provider 重复搜索 | 6.423 ms | 6.900 ms |
| 旧 SQLite 索引查询同一名称 | 2.067 ms | 2.167 ms |
| 旧索引全目录复扫，无变更，11 次 | 23.407 ms | 24.959 ms |

两条图查询均命中 `app.rs` 的定义。复用 Provider 使中位耗时下降约 85%。旧索引首次构建单次约 300 ms，扫描 631 个文件，记录 8,133 个符号、0 条项目依赖。旧索引仅支持部分查询语义，耗时不能外推为完整影响分析。另用 10 万条合成符号测试，旧子串查询的中位耗时为 13.4 ms，执行计划仅按项目定位。精确查询可同时按项目和名称定位。

| 复现步骤 | 结果 | 修复验收 |
| --- | --- | --- |
| 两个 Forge 实例同时首次打开同一目录，第三个临时连接持写锁 100 ms，使两次查询均先完成 | 4 组受控交错均返回不同 ID，其中一个 ID 与实际记录不符 | 同一路径只保留一条项目记录，并发建图只发布一个版本，登记调用返回实际项目 ID |
| 修改单文件符号，在插入新符号前用临时触发器中断写入，解除故障后关闭并重开数据库再索引 | 新哈希已提交。重试报告 1 个文件未变，旧、新符号均为 0 条 | 任一写入失败都能重试，旧快照仍然可查询，完成后仅命中新定义 |
| 在临时库移除迁移登记并修改一项已建索引定义 | 重开拒绝不匹配的结构；恢复测试移除登记并删除索引后成功重跑 | 仅在已有结构与迁移定义相符时补记版本，错误结构回滚不留登记 |
| 在导出仓库中查 `new` | 前 100 项有 60 个同名定义，基线点击仅传名字 | 选择任一行时详情定位到所选路径与符号，模糊引用明确显示推断性质 |

## 7. 同输入复测与五阶段验收

沿用上面的临时工程和 release 构建。新图库初建一次耗时 842.145 ms，覆盖 497 个源文件、8,119 个符号，跳过 136 个文件。内置图和旧索引解析范围不同。首建增加了标识符关系、按工程持久化和原子发布的成本。

| 操作 | 中位耗时 | P95 |
| --- | ---: | ---: |
| 新图库预热后查询 `open_project`，31 次 | 1.963 ms | 2.331 ms |
| 新图库无变更全量核对，11 次 | 25.949 ms | 26.345 ms |
| 主库写入 512 字节事件，空闲 | 28.542 µs | 54.667 µs |
| 主库写入同样事件，并行全量建图 | 32.000 µs | 62.334 µs |

会话写入先预热 100 次，两种负载交替各跑 5 组，每组 1,000 次 `Storage::append_event`，最终读到 10,100 条。独立图库避免长事务占用主库连接，磁盘和 CPU 仍有争用。

耐久性单独用 debug 构建、WAL、256 字节 JSON 测量。两种模式交替各开六个临时库，每库预热 100 次再逐条提交 1,000 次，重开读到全部 1,100 条。NORMAL 的中位数和 P95 为 41.084 与 70.042 µs，FULL 为 73.166 与 198.583 µs。每千次提交中位数从 51.667 ms 增至 98.664 ms，约增加 91%。当前保留 NORMAL。测试覆盖正常重开和故障注入，真断电损失窗口仍需硬件试验。

一个 JavaScript 任务样例中，两份 slot 各自修改 `src/orders.js`。预热后测 31 次，基线一次 `search_code` 中位 0.229 ms，结果约 71 tokens。共享上下文准备中位 1.225 ms，首轮直接带定义和关联测试，定位工具调用为 0 次，清单预算使用 138 / 8,000，含格式的估算约 204 tokens。两个声明的 Node 测试目标中只选择并执行了预期的 `tests/receipt.test.js`，两个工作区分别通过和失败。这里测量本地准备成本和单个样例的选测结果，模型往返时间和大样本准确率仍待实测。

| 阶段 | 实际验收 |
| --- | --- |
| 1. 身份与存储 | 多连接并发首开同一 ID，迁移中断恢复、错误结构回滚、重复重开、目录移动和替换。临时旧库升级后 `quick_check=ok`，外键异常 0。 |
| 2. 桌面初始化 | macOS 原生宿主从旧库恢复临时工程，项目卡片显示命令、规则和范围。以 Forge 源码副本实测识别了 Cargo、NSH 和 Pi 的 npm 命令及其来源。交互测试覆盖空目录、历史切换、迟到响应与重试。只读目录由应用层临时工程验证。 |
| 3. 独立增量图 | 测试插入中断、取消、改名、删除、重开、分支切换、父级忽略规则、同文件重名、缓存淘汰和真实监听。原生页面分别在小工程与 Forge 源码副本命中 `src/lib.rs:1` 和 `crates/forge-application/src/app.rs:177`。源码副本同时验证了所选定义、引用和影响结果。 |
| 4. 任务共享与隔离 | Chat、团队规划与执行、审查及合并前验证复用所属视图。两个 slot、槽位复用、无 HEAD 的 Git 仓库、部分合并、冲突暂停及恢复均有回归用例。 |
| 5. 外部图与知识 | macOS 临时工程通过实际面板初始化外部图并搜索到同一符号。真实 CLI 验证距离、离线回退和恢复。原生路由以 fake Pi 验证解读、保存、下一轮注入与来源清单。macOS 宿主验证项目知识写入，并保留 `AGENTS.md` 原有内容和确认追加的规则。不同标题分别保存由项目知识测试覆盖。规则预览覆盖编辑冲突、非法配置和符号链接。 |

在仓库根目录复跑。外部用例需要已安装 CodeGraph 1.6.7，NSH 运行器按顺序执行。宿主手工路径及隔离数据目录见[桌面测试说明](../apps/desktop/ui/README.md#offline-project-checks)。

~~~sh
cargo test --locked --offline -p forge-application workspaces:: -- --include-ignored
cargo test --locked --offline -p forge-mission-runner mission_context_and_verification_follow_the_slot_lease
cargo test --locked --offline --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml project_routes_share
scripts/agent-test.sh --force run full
scripts/agent-test.sh --force run runtime
~~~
