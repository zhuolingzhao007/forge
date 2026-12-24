# 设置模块重构设计说明

原型：`design/prototype-settings.html`（在浏览器打开可切换浅色/深色、模拟保存失败回滚、操作各分区控件）。

## 1. 现状问题（代码实证）

1. **保存语义自相矛盾**：`SettingsDialog` 底部统一写「修改不会自动保存」并提供全局「保存」按钮，但同一弹窗里 Provider 增删改立即写库（`saveProvider` / `deleteProvider`）、顶栏主题按钮立即写库，而默认模型、思考程度、沙箱、Context Mode 只在点底部「保存」时才提交。用户在 Provider 编辑器里改完默认模型后点「取消」会丢默认值修改，点「关闭」也一样。
2. **信息架构错位**：`通用` 一页塞进外观、Context Mode、快捷键提示、命令沙箱、MCP 服务器；MCP 只有只读列表和一段 JSON 字符串，配置/启停必须手改文件。
3. **控件与说明冗余**：Context Mode（二元布尔）用两张大 `ChoiceCard` 加 3 个 `InfoBox` 重复解释；沙箱选项标题塞长句、下面再叠 2 个 InfoBox。多处嵌套卡片与分割线造成「显示乱」。
4. **已有能力无入口或散落**：
   - `UiSettings.missionConfirmMode` 已持久化，但只能在 Mission 详情顶部弹层修改，且 `saveSettings` 不会同步 `missionConfirmMode` signal。
   - 内核读取 `policy.maxAgents`（1–16，默认 3）控制 Mission 并发，但 UI 从不传该值，用户无法配置默认并发。
   - 新对话默认审批策略硬编码 `allow`（`core.ts` 初始值、`resetThread`、`handlers.rs` 回退），不可配置。
   - 「总是允许」记住的规则按 thread 存在 `approvals/<thread>.json`，只能在单个对话的弹层里逐条看，无法全局查看/清理。
   - Context Mode 本地索引有现成的 `Storage::context_stats` / `purge_context_sources`，UI 无状态展示与维护入口。
   - `setColorScheme` 支持 `"system"`，但 `ui-settings.json` 校验只放行 `light|dark`，无「跟随系统」。
   - 快捷键表只有 3 条笼统说明，未包含真实绑定的候选键（↑↓ / Tab）与 `Cmd+,`。

## 2. 设计原则与保存模型

- **按心智对象分区，而不是按后端文件分区**。7 个目的地分 3 组：
  - 基础：**通用**（外观/跟随系统、输入提示、新手引导、当前工作区）、**模型**（新对话默认模型与思考程度 + Provider 主从管理；默认模型下拉支持 `searchable` 原生搜索并按供应商分组；供应商列表支持按名称/ID 或其下模型筛选；供应商详情内模型列表支持空格分隔多关键词筛选、定高滚动、点击行直接设为默认模型并高亮「当前默认」）
  - 运行与连接：**权限与安全**（新对话默认审批策略、命令沙箱、跨对话已记住的审批规则）、**上下文与记忆**（Context Mode 开关、当前项目索引统计与清理、跳转记忆/技能/进化入口）、**MCP 服务器**（全局/项目来源、启停、增删改、连接测试）、**团队**（默认确认模式、默认最大并行 Agent 数、模型默认值继承说明、项目 `.agent/project.toml` 入口）
    - 团队分区补充「概念说明」入口（`TeamConceptsPopover`）：解释流程模板（快速/标准/完整/修复/重构）、自治度 L0–L4（`key/auto/strict` 默认推导 L1/L3/L0）与验证等级 L1–L5 的区别。同组图例与说明也内嵌在团队新建页（`MissionHome`）、「验证」页（`VerifyView` 常驻 L1–L5 能力对照表）与审批详情任务卡（`验证要求 L{n}` + 说明）；文案集中在 `src/lib/teamConcepts.ts` 与 `src/lib/options.ts`，原型 `design/prototype-team-glossary.html`。
  - 系统：**数据与诊断**（存储位置与真实占用、运行时/MCP/LayerFS/模型凭据诊断、真实快捷键表）
- **即时生效 vs 表单提交分离**（遵循 NSH 设计指南「Switch 用于立即生效的设置」「普通开关不弹成功横幅，失败回滚并在控件附近解释」）：
  - Switch / Radio / 非表单 Select（主题、快捷键提示、默认模型、默认思考程度、默认审批策略、沙箱层级、Context Mode、Mission 确认模式、最大并行数）：**即点即存**，先乐观更新本地 signal 与副作用（主题色、`missionConfirmMode`、空白新对话的审批策略），失败自动回滚并在当前分区顶部内联显示错误原因。底部不再有全局「取消/保存」栏。
  - 复杂多字段表单（Provider 编辑、MCP 服务器编辑）有**自己的**「保存 / 取消」按钮，保存失败保留用户输入并在表单内报错。删除供应商 / 删除 MCP / 清空规则 / 清空索引使用就地二次确认（不叠第二层 Dialog，符合「避免叠放 overlay」）。
- **单一所有者，不绕开既有治理**：
  - 上下文全局预算由进化中心 `context_policy` 治理，设置页只展示说明并提供跳转，不开后门直写。
  - 审批策略按对话持久化规则不变：`defaultApprovalPolicy` 只影响**没有持久化策略文件的新对话**，已有对话继续读取 `policies/<thread>.json`。
  - 记忆与技能仍由「记忆」「技能」专页编辑，设置页只做上下文相关状态汇总与导航跳转。
- **组件全部走 `ui` 层**：在 `src/ui/primitives.tsx` 新增 `Switch`（包 `nsh/base` `Switch`）与 `RadioOption`/`RadioGroup` 样式封装（包 `nsh/base` `RadioGroup`/`Radio`），设置页不直接 import `nsh/base` 控件（Input/Dialog 沿用现有 `ui` 封装扩展）。颜色只用语义 token（`bg-surface`、`text-muted-foreground`、`border-border`、`text-danger` 等），不使用 hex/rgba（遮罩沿用全app统一约定）。

## 3. 新增/调整的后端接口与持久化

`ui-settings.json`（原子写入、向后兼容，无 DB migration）：
- `theme`: 增加 `"system"` 合法值。
- `defaultApprovalPolicy`: `"allow" | "ask" | "readonly"`，默认 `"allow"`（与现状一致）。
- `defaultMaxAgents`: `1..16` 整数，默认 `3`。
- `missionConfirmMode`: 已有；前端 `saveSettings` 同步 `core.missionConfirmMode` signal。

新路由（`ui-native` 薄封装，核心逻辑在可测模块）：
- `/approvals/overview`：汇总 `approvals/*.json`，关联 `runs` 的 thread 标题/项目名（找不到则显示 threadId 短码），返回每条对话的 `threadId / title / commandPrefixes / actions`。支持 `clearAll`、`clearThread`、`removeCommand`、`removeAction`（复用 `approvals::save` 的清洗规则，并即时释放对应 thread 的缓存规则——`chat_run.rs` 每次 run 读取时加载文件，无跨进程陈旧缓存问题需同步处理 `UiApprovalGate` 内存副本：检查 gate 是否缓存了 rules，若缓存则同步失效）。
- `/mcp/save`（upsert 到全局 `<data_dir>/mcp.json` 或项目 `<root>/.mcp.json`，保留文件内其他顶层字段和同名服务器的未知字段，写 `command/args/env/enabled`）与 `/mcp/delete`（从指定作用域文件删除该 server）与 `/mcp/test`（`forge_tools::mcp::probe_server` 启动 stdio 子进程，`initialize` + `tools/list`，短超时 12s，Drop 自动 kill 子进程，返回工具名列表）。
  - `/mcp/servers` 升级返回合并后的有效服务器列表（含 disabled），字段：`name, command, args, envKeys, enabled, source ("global"|"project"), file`。`McpRuntime::load` 跳过 `enabled == false` 的配置，使运行时真正停用。同名覆盖规则与运行时一致：项目 `.mcp.json` 覆盖全局 `mcp.json`（含 `enabled: false`）。
- `/context/index-stats`：`scope = canonicalize(project.root)`（与 `ToolGateway` 默认 `context_scope_path` 一致），返回 `context_stats`（`sourceCount, chunkCount, indexedBytes, returnedBytes`）；`{ purge: true }` 调 `purge_context_sources(scope, None, true)` 清理当前项目可重建索引。
- `/settings/storage` 与 `/settings/diagnostics`：合并为一个 `/settings/system-info` 返回目录占用（有界遍历）与诊断项（Pi runtime dist 是否存在、models/auth 配置状态、PATH 中 `layerfs`/`layerfs-daemon` 可执行文件、`node` 版本或路径检测——只做快速本地检查，不做网络请求）。

## 4. 快捷键

- 新增全局 `mod+,`（macOS `⌘,`）打开设置弹窗：`SettingsDialog` 组件始终挂载于 `App.tsx`，在组件根 `effect` 中 `keymap.bind("mod+,", ...)`（默认 `when` 在文本输入中也可用——`mod+,` 不属于文字输入按键，默认即可），返回解绑函数。
- 快捷键表列出真实存在的按键：`Enter` 发送、`Shift+Enter` 换行、`Esc` 关闭弹窗/候选、`↑`/`↓` 切换候选、`Tab` 插入选中候选、`⌘,`（或 `Ctrl+,`，用 `keymap.label("mod+,")` 按平台渲染）打开设置。

## 5. Motion inventory（先于页面代码编写）

| 状态变化 | 工具与 token | Reduced motion 行为 |
|---|---|---|
| 按钮/导航行 hover 与选中底色变化 | `transition duration-150`，ease-out；选中用 `bg-accent-weak text-accent`，不做跨行滑块（避免 `Each` 重用时指示器错位） | `motion-reduce:transition-none` 立即切换 |
| 按钮按压 | `active:scale-[0.98]`（图标钮 0.95），`duration-150` | `motion-reduce:active:scale-100` |
| Switch 拨动 | `thumbClass` `transition-transform duration-150 checked:translate-x-5`，`trackClass` `transition-colors` | `motion-reduce:transition-none` 即时到位 |
| Radio 选中 | 圆环与内点颜色/背景 `transition duration-150` | 即时切换颜色，文字标签同步选中态 |
| Dialog 打开/关闭 | 沿用 `Dialog animation="fade"`（与全 app 一致） | 框架 reduced-motion 即时显隐 |
| 导航切换分区 | 即时替换右侧内容（内容已就绪时不放假 skeleton、不播假 loading——指南明确要求） | 同左 |
| 内联编辑器/二次确认展开收起 | 原地显隐，不做高度补间（避免 flex 布局逐帧重算与滚动跳动） | 同左 |
| Provider 测试 / MCP 连接测试 / 刷新 / 保存等待 | 仅真实等待时显示 `loader-circle` 旋转图标 + **同行文字状态**（如「测试中…」「正在保存…」） | `motion-reduce:animate-none` 停转，文字状态照常更新 |
| 保存失败回滚 | 开关/选项立即回到已确认值，分区顶部内联错误行（`circle-alert` 图标 + `text-danger` 文字，不只靠颜色）出现 | 即时显隐 |
| 拖拽 / 滑动 / 持续流 / 声音 | none（设置模块无拖拽手势与持续流；不加音效） | — |

## 6. 状态、空态与键盘路径

- 每个分区设计空态（无 Provider、无 MCP、无记住的规则、索引为 0、未打开项目时项目作用域按钮禁用并给原因）、加载态（按钮 disabled + 文字「…中」防重复提交）、错误态（内联错误文本 + 恢复动作）。
- 键盘：`Tab`/`Shift+Tab` 按视觉顺序遍历左侧导航与右侧控件（左侧导航用 `Btn`，右侧全部用 `nsh/base` 语义控件：`Button`、`Switch`、`RadioGroup`/`Radio`、`Select`、`Input`）；`RadioGroup` 方向键在组内移动（`axis` 显式声明）；`Esc` 关闭设置弹窗（表单内编辑中若有点击外部误关风险，沿用 `onCancel` 关闭，未保存表单输入只在弹窗本次会话内保留或放弃——与现有一致）；`⌘,` 打开设置。
- 无障碍：每个 `Switch`/`RadioGroup`/`Select`/`Input` 均有 `accessibilityLabel`；图标按钮有 `label`（`IconBtn` 自动映射 `accessibilityLabel`）与关键按钮 `testID`；状态均带文字或图标（启用/停用、已配置/未配置凭据、连接成功/失败、保存失败）。
