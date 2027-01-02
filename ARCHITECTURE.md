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
| UI 组装与跨域连接 | `src/store.ts` | 构造各领域、连接明确命令；不实现领域状态迁移 | 组合入口与领域模块分离（待收紧） |
| Mission 决策 | `forge-mission` | 从状态与命令生成事件 | 决策回归、与 runner/宿主分离 |
| Mission 持久化与租约 | Mission 服务及存储适配层 | 原子提交状态与事件，核验代次和顺序 | 真实临时数据库回归；具体存储依赖待下沉 |
| Mission 执行 | `forge-mission-runner` | 调用领域命令、工具网关和运行时；不自行决定领域迁移 | `RunnerHooks` 与执行/恢复回归；接口待缩窄 |
| 桌面原生桥 | `ext/ui-native` | 参数校验、身份校验、服务调用、展示转换；直接从所属模块导入依赖 | 类型契约、路由回归、`native-import` 门禁；生产模块不通过根模块的 glob 中转依赖 |
| 工具与 Pi | `forge-protocol`、`forge-tools`、`forge-runtime`、`runtime/pi` | 协议传输、网关策略、会话生命周期分离 | Rust/Pi 协议与工具回归 |
| SQLite | `forge-store` | 通过拥有它的服务或窄端口访问 | crate 依赖门禁；存量直连依赖持续收敛 |

## 方案选择

仅把 `StoreCore` 参数改成 `Pick` 能减少可见字段，但仍允许多个模块直接写同一状态。采用领域拥有状态与命令的方案：`createConversationState()` 返回 `view` 和 `commands`，组合入口将只读视图合入共享选择器，只把必要命令传给调用者。沿用 NSH 的 `Signal` / `Accessor`，不引入另一套状态框架。

Rust 沿用现有 crate 分层，在需要隔离的领域/存储边界引入窄端口与适配器；不为每个结构体机械增加 trait。

## 已落实的调用链

`store.ts` 构造 `createConversationState()`，只将 `view` 传给 `createCore(view)`。组件和读取方无法调用这些状态的 `.set` / `.update` 或修改时间线、待发送队列数组。`chat.ts` 协调请求与视图代次，`review.ts` 仅获得移除改动命令，`verification.ts` 仅获得记录验证命令，`live.ts` 通过实时帧命令更新对话。角色车道模块只负责车道列表与打开请求，将会话切换交给 chat，内部切换命令不暴露给组件。

会话切换先保存原线程队列，再重置视图；历史读取同时核对视图代次和车道请求是否仍有效。定向回归覆盖角色切换、队列恢复、迟到历史、宿主重启、乱序实时帧、取消的持久化终态和保存失败。类型反例随 `nsh check` 运行。

原生桥的生产模块显式导入其使用的 `host_runtime`、`ui_live`、`ui_settings`、协议与标准库符号。根模块只为独立测试保留有限的 `cfg(test)` 兼容导入；生产模块不再依赖 `use super::*`。新增顶层 wildcard 导入会被架构门禁拒绝，NSH 框架 prelude 除外。测试在需要时直接导入其依赖，不让生产模块为测试承担无关依赖。

前端纯转换函数与标签映射归属 `src/lib/`（如 `lib/mentions.ts`、`lib/attachments.ts`、`lib/labels.ts`），文件图标资源包加载归属 `state/files.ts` 并经 `store.ts` 暴露给组件。`codeMap` 共享几何类型独立在 `lib/codeMapTypes.ts`，布局、路由与标签标注之间不再形成类型导入环。`ui-layer` 与 `ui-cycle` 门禁覆盖 `src/` 与 `App.tsx`，同时拦截同行多条 import、`.ts` 后缀和动态 import 绕过。

## 文件体量与检查左移

500 行作为职责审查信号，800 行作为新生产源文件的硬上限。按完整物理行统计，计入注释、空行及内联测试；排除独立测试、词典、生成代码和构建目录。存量超长文件使用逐文件上限，禁止扩大基线。拆分的验收依据是职责、依赖和可见性，不能用多一层转发或暴露内部状态来换取行数。

修改前与边界变化后运行 `scripts/agent-test.sh run arch`；新增边界规则先加入可复现违规的反例。交付运行 `python3 scripts/delivery.py verify`，覆盖架构门禁及受影响构建和行为测试，成功后提交、推送并等待当前提交的 CI。

## 完成审计清单

- [x] 对话信号的跨域 `.set` / `.update` 改为所属模块命令，覆盖后台执行、切换、乱序、取消与失败语义。
- [ ] 其余共享状态逐项确定拥有者，移除完整可写 core 和组件对业务状态的直接写入。
- [ ] Rust 服务收敛到必要依赖，具体存储访问下沉到明确适配边界。
- [x] 原生桥生产模块移除根模块 wildcard 中转的隐式依赖，各模块显式依赖自身使用的服务与类型。
- [ ] 分层、状态归属、公开接口和导入无环均有相应的类型或架构检查；检查有反例回归。
- [ ] 全仓模块公开入口、状态/资源归属及允许依赖有可核对清单（存量 >800 行基线已清零，保留 500 行审查提醒继续收敛职责）。
- [ ] 本地交付验证、当前提交的 CI 与逐项完成审计均通过。

上述清单覆盖整个架构目标。单条调用链、单轮 PR 或现有测试通过，均不代表整项目架构目标完成。

当前仍有 9 个 Rust crate 的存量 `forge-store` 生产依赖（不含测试用 `[dev-dependencies]`）和 0 个超过 800 行的基线文件（存量超长基线已清零）；`forge-verification` 通过 `forge-domain::VerificationStore` 窄端口读写缓存与验证结果，生产代码不再依赖 `forge-store`；其计划配置、工作区指纹与命令执行分别拆到 `config.rs`、`fingerprint.rs`、`runner.rs`。MCP 配置文件管理拆到 `mcp/config.rs`，运行租约与恢复原子操作拆到 `store/resume/lease.rs`。`forge-application` 的 agents、teams、evolution、lab、observations、recovery 及 evolution/code_patch 已按职责拆为私有子模块，公开导出路径保持不变。工具目录与策略类型分别归属 `forge-tools/src/catalog.rs`、`policy.rs`，读取工具按文本读取、结构检查、符号查询拆到 `tools_read/` 私有子模块；可观测性拆为 `spans.rs`、`report.rs`、`analysis.rs`；自动进化的确定性文案模板拆到 `evolution/auto/draft.rs`；Mission attempt 的写入守卫与上游交接格式化拆到 `runner/attempt/` 私有子模块。前端共享类型已按领域拆到 `src/types/`（common/settings/chat/knowledge/fabric/graph/evolution/git/observability 及已有 mission/plugins/scope），`src/types.ts` 仅保留类型再导出；`forge-host` 与 `forge-evaluation` 不再依赖 `forge-store`，`forge-nsh` 通过 `RunService` 读取快照与事件，仅在测试中使用内存存储。准确路径与上限见 `scripts/arch-baseline.json`，实时审查清单用 `python3 scripts/check-arch.py --size-report` 获取。后续先收敛其余共享状态和 Mission 存储/租约适配边界，再按这些归属治理长文件，并补公开入口与依赖无环检查。只隐藏对话 setter 尚不能证明所有嵌套数据不可变，也不能证明其余共享 core 已完成治理。
