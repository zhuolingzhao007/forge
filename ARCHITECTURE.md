# 模块边界与架构验收

Forge 的目标是按业务职责组织的模块化工程。文件长度是审查信号；边界以状态归属、公开操作、依赖方向和可执行检查为准。

## 不变量

1. 每份业务状态有一个写入模块；跨域读取用只读视图，跨域写入用有业务含义的命令。
2. 组件只发起动作和渲染数据，状态模块协调异步，Rust 服务决定业务规则，存储适配层持有事务。
3. 模块只接收实际需要的能力。领域决策不依赖桌面、Pi、具体数据库或宿主环境。
4. 公开 API 与协议具有明确类型；序列化、兼容读取和行为测试同步维护。
5. 发现可静态判断的越界，先补会失败的检查，再调整调用链；不增加基线来容纳新违规。

## 归属

| 边界 | 唯一归属 | 调用者能做什么 | 强制方式 |
|---|---|---|---|
| 对话身份、执行状态、时间线 | `apps/desktop/ui/src/state/conversation.ts` | 读取视图；加载历史、开始/结束一轮、记录验证、移除已撤销的改动 | 原生 `Accessor` 隐藏 setter、只读数组、按调用者裁剪的命令类型、`stateContracts.ts` 和行为回归 |
| 各领域异步动作 | `src/state/<领域>.ts` | 捕获身份和请求代次，调用服务，向所属状态提交结果 | 身份/乱序回归、单向导入门禁 |
| 其余共享信号 | `src/state/owners/*.ts` | 每个 owner 独占信号并提供只读视图与命令能力 | 信号不在 `core.ts` 创建；`ui-state-owner` 门禁拒绝同一字段被多个状态模块写入 |
| UI 组装与跨域连接 | `src/store.ts` | 构造各领域、连接语义命令；公开 `AppState` 前剥离内部命令 | `PublicState` 类型与运行时双重去写能力；`stateContracts.ts` 类型反例 |
| Mission 决策 | `forge-mission` | 从状态与命令生成事件 | 决策回归、与 runner/宿主分离 |
| Mission 持久化与租约 | Mission 服务及存储适配层 | 原子提交状态与事件，核验代次和顺序 | 真实临时数据库回归；具体存储依赖待下沉 |
| Mission 执行 | `forge-mission-runner` | 调用领域命令、工具网关和运行时；不自行决定领域迁移 | `RunnerHooks` 与执行/恢复回归；接口待缩窄 |
| 桌面原生桥 | `ext/ui-native` | 参数校验、身份校验、服务调用、展示转换；直接从所属模块导入依赖 | 类型契约、路由回归、`native-import` 门禁；生产模块不通过根模块的 glob 中转依赖 |
| 工具与 Pi | `forge-protocol`、`forge-tools`、`forge-runtime`、`runtime/pi` | 协议传输、网关策略、会话生命周期分离 | Rust/Pi 协议与工具回归 |
| SQLite | `forge-store` | 实现领域端口；组合根与仍需事务/多资源协调的服务通过显式依赖访问 | crate 依赖、依赖环与 allowlist 门禁；直连数冻结在 4 个 |

## 模块公开入口与归属清单

前端以 `createAppState()` 为唯一公开组合入口。公开值只有 `Accessor`、派生函数和业务动作；通用 owner 命令不进入 `AppState`。

| 公开工厂 / 模块 | 状态或资源唯一归属 | 调用者拿到什么 | 允许依赖 |
|---|---|---|---|
| `state/conversation.ts` · `createConversationState()` | 对话身份、运行状态、时间线、队列、实时帧 | `view` 与裁剪后的 `ConversationCommands` | `lib/turns`、领域类型 |
| `state/owners/catalog.ts` · `createCatalogState()` | 项目/run 列表、模型目录、provider、持久化 UI 设置、环境目录与后端状态 | 只读 view；字段命令仅交给 `settings.ts` 等明确所有者 | `lib`、类型、`publicState` |
| `state/owners/chat.ts` · `createChatState()` | 会话配置、草稿、run 投影、active/live run、task alert、工具展开 | 只读 view；跨域修改经 `setModel`、`setDraft`、`setTaskAlert` 等语义命令 | `lib`、类型、`publicState` |
| `state/owners/workspace.ts` · `createWorkspaceState()` | 导航、设置/引导可见性、右侧面板、项目树、文件预览、通知 | 只读 view；跨域修改经 `navigate`、`setRightPanelOpen`、`setSettingsOpen` 等语义命令 | `lib`、类型、`publicState` |
| `state/owners/mission.ts` · `createMissionState()` | Mission 列表、选择、详情、事件、轨迹、确认模式、attempt 工具 | 只读 view；字段命令只交给 `mission.ts` | 类型、`publicState` |
| `state/owners/approval.ts` · `createApprovalState()` | 审批详情打开、侧栏关闭、当前 review item | `show/open/clear/dismiss/resetDismissed` 语义命令 | `lib/approvalReview`、`publicState` |
| `state/owners/deletion.ts` · `createDeletionState()` | task/mission 待删目标及各自 busy/error | 只读 view；task 与 mission 各由对应删除流程写 | 类型、`publicState` |
| `state/owners/knowledge.ts` · `createKnowledgeState()` | knowledge、experience、knowledge busy | 只读 view；字段命令仅交给 `knowledge.ts` | 类型、`publicState` |
| `state/owners/verification.ts` · `createVerificationState()` | verify busy、当前 turn | 只读 view；字段命令仅交给 `verification.ts` | `publicState` |
| `state/owners/attachments.ts` · `createAttachmentState()` | 待发送附件 | 只读 view；字段命令仅交给 `attachments.ts` | 类型、`publicState` |
| `state/core.ts` · `createCore(conversation.view)` | 不创建信号；聚合 owner view/命令并派生 `anyBusy/modelSpec/filteredTasks` | 各 slice 只接收显式 `Pick<StoreCore,...>` 与 `Pick<StoreCommands,...>` | conversation view、各 owner 工厂 |
| `state/publicState.ts` | 只读状态与内部命令的边界转换 | `PublicState<T>`、`toPublicState()`、`createStateCommands()` | NSH `Accessor` |

每个泛化字段命令（`commands.<field>.set/update`）当前最多由一个状态模块写入；跨域写入使用 `core.ts` 中的业务语义动作。`ui-state-owner` 门禁会拒绝两个状态模块同时写同一字段。

Rust workspace 以 `ALLOWED_RUST_DEPS` 为可执行依赖清单。领域端口位于 `forge-domain`，SQLite 适配器只位于 `forge-store`。

| crate / 公开入口 | 资源归属 | 允许的生产内部依赖 | 存储边界 |
|---|---|---|---|
| `forge-domain` | 领域类型与端口 | 无 | 拥有 `VerificationStore`、`ProjectIndexStore`、`ObservabilityStore`、`ArtifactRepository`、`WorkspaceRepository` |
| `forge-store` | SQLite `Storage` | `forge-domain` | 实现领域端口，保留原类型路径 re-export |
| `forge-project` | 发现、索引、失效 | `forge-domain` | `ProjectIndexStore`；store 仅 dev-dependency |
| `forge-observability` | span、报告、分析 | `forge-domain` | `ObservabilityStore`；store 仅 dev-dependency |
| `forge-verification` | 配置、计划、执行、缓存 | `forge-codegraph`、`forge-domain`、`forge-environment`、`forge-intelligence`、`forge-provider-sdk` | `VerificationStore` |
| `forge-artifacts` | CAS 文件布局与 artifact 协调 | `forge-domain` | `ArtifactRepository`；store 仅 dev-dependency |
| `forge-workspace` | copy-on-write layer、物化与 merge | `forge-artifacts`、`forge-domain` | `WorkspaceRepository`、`ArtifactRepository`、`ProjectIndexStore` |
| `forge-protocol` / `forge-runtime` / `forge-codegraph` | 协议、Pi 会话、图 provider | `forge-domain`；runtime 另依赖 `forge-protocol` | 无 SQLite 依赖 |
| `forge-knowledge` / `forge-tools` | 知识、经验、工具网关与多类运行记录 | 显式 allowlist（见 `scripts/check-arch.py`） | 仍直接协调 `forge-store`；禁止新增越界依赖 |
| `forge-mission` / `forge-application` | Mission 事务/租约与组合根 | 显式 allowlist | 组合根和事务边界持有 `Storage`；禁止新增越界依赖 |
| `forge-mission-runner` | Mission 执行、评审、验证、合并 | 显式 allowlist | 无 Cargo 级 `forge-store` 依赖；通过注入服务/仓库工作，仍经 `Forge` 传递现有存储能力 |
| `forge-nsh` / `forge-host` | 桌面桥接与宿主入口 | `forge-application`、`forge-domain`、`forge-protocol`（host 另含 `forge-nsh`） | 无 `forge-store` 依赖 |

## 方案选择

仅把 `StoreCore` 参数改成 `Pick` 能减少可见字段，但仍允许多个模块直接写同一状态。因此先由 `state/owners/*.ts` 独占信号创建，再由 `createCore()` 只组合只读 view 与命令能力；各 slice 声明自己实际使用的 view/命令 `Pick`，`store.ts` 在公开前剥离内部命令。`PublicState<T>` 与 `stateContracts.ts` 同时从类型和运行时约束公开边界。沿用 NSH 的 `Signal` / `Accessor`，不引入另一套状态框架。

Rust 沿用现有 crate 分层，在需要隔离的领域/存储边界引入窄端口与适配器；不为每个结构体机械增加 trait。

## 已落实的调用链

`store.ts` 构造 `createConversationState()`，只将 `view` 传给 `createCore(view)`；其余信号分别由 `owners/*.ts` 创建。`createCore()` 不再创建信号，组件拿到的 `AppState` 经 `toPublicState()` 移除所有 `.set` / `.update`，也看不到内部 owner 命令。`chat.ts`、`settings.ts`、`files.ts`、`mission.ts`、`knowledge.ts`、`verification.ts`、`live.ts`、`taskDeletion.ts` 等只接收声明的 `Pick<StoreCore,...>` 与 `Pick<StoreCommands,...>`。`review.ts` 仅获得移除改动命令，`verification.ts` 仅获得记录验证命令，`live.ts` 通过实时帧命令更新对话；审批状态只经 `show/open/clear/dismiss/resetDismissed` 修改，task 与 mission 的删除 busy/error 各自独立。角色车道模块只负责车道列表与打开请求，将会话切换交给 chat，内部切换命令不暴露给组件。

会话切换先保存原线程队列，再重置视图；历史读取同时核对视图代次和车道请求是否仍有效。定向回归覆盖角色切换、队列恢复、迟到历史、宿主重启、乱序实时帧、取消的持久化终态和保存失败。类型反例随 `nsh check` 运行。

原生桥的生产模块显式导入其使用的 `host_runtime`、`ui_live`、`ui_settings`、协议与标准库符号。根模块只为独立测试保留有限的 `cfg(test)` 兼容导入；生产模块不再依赖 `use super::*`。新增顶层 wildcard 导入会被架构门禁拒绝，NSH 框架 prelude 除外。测试在需要时直接导入其依赖，不让生产模块为测试承担无关依赖。

前端纯转换函数与标签映射归属 `src/lib/`（如 `lib/mentions.ts`、`lib/attachments.ts`、`lib/labels.ts`），文件图标资源包加载归属 `state/files.ts` 并经 `store.ts` 暴露给组件。`codeMap` 共享几何类型独立在 `lib/codeMapTypes.ts`，布局、路由与标签标注之间不再形成类型导入环。`ui-layer` 与 `ui-cycle` 门禁覆盖 `src/` 与 `App.tsx`，同时拦截同行多条 import、`.ts` 后缀和动态 import 绕过。

## 文件体量与检查左移

500 行作为职责审查信号，800 行作为新生产源文件的硬上限。按完整物理行统计，计入注释、空行及内联测试；排除独立测试、词典、生成代码和构建目录。存量超长文件使用逐文件上限，禁止扩大基线。拆分的验收依据是职责、依赖和可见性，不能用多一层转发或暴露内部状态来换取行数。

修改前与边界变化后运行 `scripts/agent-test.sh run arch`；新增边界规则先加入可复现违规的反例。交付运行 `python3 scripts/delivery.py verify`，覆盖架构门禁及受影响构建和行为测试，成功后提交、推送并等待当前提交的 CI。

## 完成审计清单

- [x] 对话信号的跨域 `.set` / `.update` 改为所属模块命令，覆盖后台执行、切换、乱序、取消与失败语义。
- [x] 其余共享状态逐项确定拥有者，移除完整可写 core 和组件对业务状态的直接写入。
- [x] Rust 服务收敛到必要依赖，具体存储访问下沉到明确适配边界。
- [x] 原生桥生产模块移除根模块 wildcard 中转的隐式依赖，各模块显式依赖自身使用的服务与类型。
- [x] 分层、状态归属、公开接口和导入无环均有相应的类型或架构检查；检查有反例回归。
- [x] 全仓模块公开入口、状态/资源归属及允许依赖有可核对清单（存量 >800 行基线已清零，保留 500 行审查提醒继续收敛职责）。
- [ ] 本地交付验证、当前提交的 CI 与逐项完成审计均通过。

上述清单覆盖整个架构目标。单条调用链、单轮 PR 或现有测试通过，均不代表整项目架构目标完成。

当前 `scripts/arch-baseline.json` 中仍有 4 个 `forge-store` 生产直连：`forge-application`、`forge-knowledge`、`forge-mission`、`forge-tools`；新增依赖由 allowlist 直接拒绝。`forge-project` 通过 `ProjectIndexStore`、`forge-observability` 通过 `ObservabilityStore`、`forge-verification` 通过 `VerificationStore`、`forge-artifacts` 通过 `ArtifactRepository`、`forge-workspace` 通过 `WorkspaceRepository` 隔离 SQLite；`forge-mission-runner` 已移除 Cargo 级 `forge-store` 依赖。剩余四者分别是组合根、Mission 事务/租约边界，以及知识/工具的多资源协调服务；它们的具体边界和限制已在上表列明，不能把依赖数字下降表述成所有运行时代码都已脱离 `Storage`。

前端共享信号全部由 `state/owners/*.ts` 独占创建，`state/core.ts` 不创建信号；所有泛化字段命令最多有一个状态模块写入，跨域写经语义动作，公开 `AppState` 不含写能力或内部命令。`check-arch.py` 新增 `ui-state-owner`、`ui-state-write`、`rust-cycle` 和全 crate 依赖 allowlist；`check-arch.test.py` 与 `stateContracts.ts` 提供正反例。仍有 63 个超过 500 行的审查提醒文件，0 个超过 800 行的文件；准确清单用 `python3 scripts/check-arch.py --size-report` 获取。最后一项仍以本地验证和最新提交 CI 结果为准。
