# Forge 仓库开发规范

Forge 是本地优先的软件工程 Agent 平台。NSH 桌面端是产品入口，Rust 服务负责业务决策、工具执行和持久化，Pi 子进程负责模型调用。首次搭建见 [README](README.md#build--test)。
代码、类型、测试和可执行门禁是第一事实来源；文档只提供导航与约束说明。文档与实现冲突时，先核对代码和测试，再同步修正文档。

新建 worktree 或恢复任务后，先确认实际仓库根目录、分支与当前规则；不得复用已删除任务或旧 worktree 的路径。运行 `python3 scripts/agent_rules.py` 检查规范文件及其本地引用均被版本跟踪。

## 工程原则（模块化、SOLID、Shift left）

- **模块化。** 按业务职责和变化原因划界；每个模块能说清公开入口、状态或资源归属、允许依赖与验证入口。文件长度只是审查信号，不能靠转发层、扩大接口或暴露内部状态换取行数下降。
- **SOLID 落地。** 一个模块承担一个变化原因；通过现有机制扩展复用，不逐处打补丁；同一契约的实现必须可替换并共享行为测试；调用者只接收实际需要的接口；领域规则依赖窄端口，由存储或宿主适配器实现。抽象只用于已复用能力或隔离不稳定依赖，不为单次调用制造包装层或宽大的“上帝端口”。
- **Shift left。** 能静态判断的边界在实现前补类型、契约或架构反例；门禁先能复现违规，再修改调用链。`arch` 检查在动手前和边界调整后运行，CI 只做最终复核。

## 分支与交付

- 遵循 `CONTRIBUTING.md`：从最新 `origin/master` 创建功能分支；主工作区有在途修改时使用独立 worktree，不暂存、重置或覆盖其他任务。不得直接在 `master/main` 开发、提交或推送；只暂存当前任务的路径或差异块。
- 固定交付顺序：`python3 scripts/delivery.py verify` → `git commit` → `python3 scripts/delivery.py publish` → 跟进当前提交的 `CI gate`。本地验证通过后立即提交并发布，不把等待 CI 当作推送前置；禁止用 `git push` / `gh pr create` 绕过验证记录。提交钩子改写文件、源码变化或主线更新后重新验证；需提交的生成产物一并更新。
- 合并只在用户授权后执行，且最新提交的 `CI gate` 必须成功、分支与主线同步；失败、取消、跳过或尚未运行均不得合并，不使用管理员绕过。

## 每次迭代（先分流，再动手）

1. **先判断改动类型并确定推进方式。**
   - **单点小改 / 局部修复**：直接做最小完整改动，沿用现有分层，不顺手加无关抽象。
   - **横切能力 / 新模块 / 重复 ≥ 3 处**（如国际化、权限、布局/表格、格式化、状态机、批量迁移）：
     - 先查成熟标准、平台原生能力或现有底层机制，不直接硬编码或逐处打补丁。
     - 先定单一事实源、状态/资源 owner、公开签名、允许依赖和边界检查；只有需求有歧义或决策不可逆时才请求确认，**禁止为了“让旧测试少改/不红”而选脆弱方案**。
     - 同一类机械改动重复 ≥ 3 处且非简单单行替换时，先做 1 个样板，再写可复跑脚本/codemod 批量执行与校验。
   - **一次有界定位后必须推进。** 每轮工作必须产生代码改动、可复现验证结果或明确阻塞；不得用重复读取规则、查询状态、查看进程或轮询 CI 充当进展。
2. **确定验收行为与定位实现。** 从用户实际入口写清触发动作、预期结果和要保留的行为，以代码与测试断言为事实来源。先看 `git status --short` 和相关 diff，按下表读相邻实现与测试样板；改动共享符号前用 `codegraph explore <符号>` 查调用方和测试，索引缺失时用 `rg` 核对。
3. **按职责设计边界并沿一条调用链完成改动。** 保持单向依赖（`components → state → api → 原生桥 → service → store`）。每份状态只有一个写入模块，规则在 owner 中实现一次，再接通调用方；同步类型、序列化、旧数据读取和测试桩。slice 只接收所需的 view/command `Pick`，跨域写入使用语义动作。同一绕路出现第 2 次时回到根机制重新设计，并固化成会失败的检查。
   - **接口与实现分离。** 入口组装、领域决策、查询缓存、持久化映射与协议转发分别归属明确模块；纯转换归 `lib/`，状态写入与事务边界集中。Rust 端口放领域层、适配器放存储层，TS 用窄类型和只读视图守住边界；不为缩短文件暴露内部状态或增加转发层。
4. **测试与检查左移。** 编写或更新能暴露问题的行为测试和门禁反例（不删断言、不跳过、不弱化校验），覆盖关键路径、失败分支、重试、取消、乱序、断连和持久化结果。动手前和每次边界调整后运行 `scripts/agent-test.sh run arch`；静态规则先有反例再实现检查。长测试运行期间冻结工作树；同一 `agent-test` 锁只运行一个任务，结束并核对结果后再改代码。
5. **复核并立即交付。** 本地通过后检查 `git diff --cached` 与 `git diff --cached --check`，沿用 `type(scope): summary` 提交，立即 `publish`，再跟进当前提交 CI；失败按日志修复、验证再推送。最终说明行为变化、实际验证和未覆盖项；没有代码改动或验证证据时不得宣称完成。

## 从哪里开始

| 改动 | 入口与归属 | 代码与测试入口 |
|---|---|---|
| 桌面、设置、原生桥 | `apps/desktop/ui/App.tsx` → `src/store.ts` 组装各领域 → `src/api.ts`（`src/api/`）→ `ext/ui-native/src/lib.rs` | `apps/desktop/ui/tests/` · `apps/desktop/ui/README.md` |
| 项目初始化与代码图 | `src/state/project.ts` → `ext/ui-native/src/project.rs` → `forge-application/src/workspaces.rs`，发现与建图分别归 `forge-project` 和 `forge-codegraph` | `crates/forge-project/src/` · `crates/forge-codegraph/src/` |
| 业务服务 | `crates/forge-application/src/app.rs` 提供 `Forge`，`execution.rs` 管理普通对话执行，领域类型在 `forge-domain` | `crates/forge-application/src/` · `crates/forge-domain/src/` |
| 对话、团队任务 | 桌面 `src/state/chat.ts`、`live.ts` 对应原生桥 `chat_run.rs` 与 `/live`。`src/state/mission.ts` 对应原生桥 `mission/`，`forge-mission` 决策与调度，`forge-mission-runner` 执行 | `apps/desktop/ui/src/state/` · `crates/forge-mission/src/` · `crates/forge-mission-runner/src/` |
| 工具与 Pi 会话 | `forge-protocol` 定义协议，`forge-tools` 实现网关，`forge-runtime` 管理会话，`runtime/pi/src/` 对接 Pi SDK | `crates/forge-tools/src/` · `crates/forge-runtime/src/` · `runtime/pi/src/` |
| SQLite 与恢复 | `crates/forge-store/src/` 管理读写，`crates/forge-application/src/recovery.rs` 协调恢复 | `migrations/` · `crates/forge-store/src/migrations.rs` |

## 实现范式

### 桌面功能（纵向样板：`CodeMapView.tsx` → `state/graph.ts` → `/graph/search` → `ext/ui-native/src/engineering/graph.rs` → `forge-codegraph::EngineeringGraphService`）

- **单向分层与复用。** `components/` 与 `App.tsx` 不运行时直连 `api` 或 `state/`（纯函数与常量放 `lib/`，加载动作经 `store.ts` 下发；`import type` 允许）；`state/` 不反引 `components/`、`ui/` 或 `store`；`lib/` 不引 `ui/` 或 `store`，`lib/` 与 `ui/` 不引 `state/`、`components/` 或 `api`；`src/` 与 `App.tsx` 的相对导入保持无环。页面先查 `src/ui/` 与 `theme.json`，领域组件放 `src/components/<领域>/`；组件只声明用到的状态和回调（参考 `components/graph/SymbolDetail.tsx`）。
- **页面与状态。** 主导航在 `src/lib/navigation.ts`、`App.tsx` 注册；设置页在 `src/lib/settings.ts`、`SettingsDialog.tsx` 注册。`PageOutlet` 用 `load`/`reloadOn` 声明加载与刷新。局部草稿归组件，纯转换归 `src/lib/`，领域状态和异步动作归 `src/state/<领域>.ts` 的 `createXxx`，共享信号由 `state/owners/*.ts` 独占创建，`core.ts` 只组合只读视图和命令能力。
  对话身份、执行状态、时间线及待发送队列由 `state/conversation.ts` 持有；`createAppState` 通过 `PublicState` 移除公开 setter，并剥离内部 owner 命令。slice 只声明实际需要的 view/命令 `Pick`；跨域写经 `core.ts` 的语义动作。禁止组件 `.set/.update`、完整可写 core 或两个状态模块写同一字段。
- **国际化。** 新增或修改用户可见文案必须写入 `src/i18n/locales/zh/` 与 `en/` 对应命名空间（保持 key 对齐），代码里只用 `t(...)` / `msgKey(...)`，禁止新增裸中文或用中文原文做 key。
- **动效与过渡（默认行为）。** 分段选择/Tab/开关切换、条件出现的工具栏或面板、展开收起、弹层进出、详情切换都必须有过渡，禁止无过渡硬切或颜色瞬跳。统一复用 `src/ui/motion.ts` 的 `MOTION` 时长常量与 `COLOR_MOTION_CLASS`/`CONTROL_MOTION_CLASS`、`src/ui/MotionView.tsx` 的 `EntryView`/`SwitchView`（如 `DETAIL_IN`/`CARD_IN`/`FADE_IN`）及 `src/ui/Disclosure.tsx`，不另写散落的 `duration-150` 或 `setTimeout` 假动画；内联 `style` 颜色/尺寸变化需显式给 `transitionProperty` 与 `transitionDuration`。所有动效必须支持 `reduceMotion()`（inline `transitionDuration: reduceMotion() ? 0 : ...` 或 `motion-reduce:transition-none`），只用 `opacity`/位移/颜色动画、不引起行高跳动，不阻塞点击且不丢失 `testID`。
- **异步、路由与体量。** 请求前捕获项目/任务/选择标识，返回时核对标识与顺序；Mission 分离详情、事件、轨迹游标；`/live` 只请求活跃 ID 与已见版本，项目切换时在 `resetProjectState` 清理缓存。接口路径与类型放 `src/api/` 并同步 Rust 生成类型和 Mock。源文件超过 500 行审查职责边界，新增非测试源文件 ≤ 800 行；改动已超长基线文件时优先按职责拆分。
- **界面验收。** 涉及可见布局或交互的改动，除自动化测试外，在目标任务启动实际应用并验收主窗口关键路径；fixture 截图只算 fixture evidence，不能替代真实应用验收。无法启动真实应用时明确标注未覆盖，不宣称完成。

### Rust、运行时与数据

- **模块边界。** `forge-domain` 零内部依赖，`forge-protocol`/`forge-store` 仅依赖 `forge-domain`，`forge-application` 不依赖 `forge-host`/`forge-nsh`/`forge-mission`/`forge-mission-runner`。每个 workspace crate 的内部依赖受 `scripts/check-arch.py` 的显式 allowlist 约束；**新增 crate 或业务模块不得新增对 `forge-store` 的直连依赖**，应依赖 `forge-domain` 窄端口或注入服务。删除 Cargo 依赖边后继续审计 `Arc<Forge>::storage` 等间接访问；剩余直连必须说明属于组合根、事务边界还是待治理服务，不能把依赖数下降表述为运行时完全解耦。
- **决策与会话。** 入口处理参数、错误和展示，业务规则下沉到所属 Rust 服务。普通对话经 `PreparedTurn::start` 取得 `RunExecution`，事务提交后再发终态。Mission 由 `MissionService` 决策并领取租约，写入核对事件序号与执行代次。桌面与 Mission 共用 `run_prompt_turn`，按 `sessionId`/`invocationId` 隔离事件并释放资源。
- **工具、工程与存储。** 工具走 `ToolHandler` 与 `ToolGateway`，保留白名单、审批、写入范围、路径校验与 `expected_hash`；变更协议核对 Rust 与 Pi 两端，Pi stdout 只写 NDJSON。工程操作以 `project_for_workspace` 校验身份，隔离任务用 `slot_graph`。迁移只追加 `migrations/NNNN_*.sql` 并注册到 `MIGRATIONS`；状态与事件同事务提交；测试用临时数据目录。

## 按需研究

引入新依赖、进行高成本迁移，或提出缺少同输入基线的性能优化时，先查当前实现和测试，比较保持现状与成熟替代方案（避免因图省事引入脆弱自造轮子）。仍有关键未知时再做有限实验，把问题、环境、命令、结果和结论写在 PR 描述中；不得为过实验放宽既有目标或护栏。

## 架构门禁（规则 → 强制检查）

| 规则 | 由什么强制 |
|---|---|
| Rust 分层（`domain` 零内部依赖、`protocol`/`store` 仅依赖 `domain`、`application` 不依赖壳层、`forge-store` 不新增直连方） | `python3 scripts/check-arch.py`（CI `changes` job + 本地提 PR 前） |
| Rust workspace 内部依赖方向与无环 | `python3 scripts/check-arch.py` 的 `rust-layer`、`rust-cycle` 与 `ALLOWED_RUST_DEPS`；`check-arch.test.py` 正反例 |
| 桌面端单向分层与导入无环（`components`/`App.tsx` 不运行时引 `api`/`state`，`state` 不引 `ui`/`store`，`lib` 不引 `ui`/`store`，相对导入无环） | `python3 scripts/check-arch.py` 的 `ui-layer`、`ui-cycle` 检查及反例回归（`import type` 与 `{ type X }` 不触发分层拦截，仍计入无环检查） |
| 组件不直接写 store/state；每个泛化 owner 命令字段只有一个状态模块写入 | `python3 scripts/check-arch.py` 的 `ui-state-write`、`ui-state-owner` 检查及反例回归 |
| 原生桥生产模块显式声明顶层导入，禁止父模块 wildcard 中转（NSH prelude 除外） | `python3 scripts/check-arch.py` 的 `native-import` 检查及反例回归 |
| 公开 `AppState` 不暴露任何信号 setter 或内部 owner 命令；时间线与队列数组只读、内部车道协调命令不导出给组件 | `nsh check`（`tests/support/stateContracts.ts` 类型反例） |
| 国际化词典 `zh`/`en` key 对齐且不新增裸中文 UI 文案 | `python3 scripts/check-arch.py`（存量记录在 `scripts/arch-baseline.json`） |
| Rust crate、桌面入口/前端/原生桥与 Pi 源文件超过 500 行提醒，≤ 800 行硬限制，存量超长文件只减不增 | `python3 scripts/check-arch.py`（`file_size` 基线棘轮；`--size-report` 查看审查清单；排除独立测试、词典、生成文件和构建目录，计入内联测试、注释和空行） |

新增违规必须修复结构或边界，禁止随意扩大 `scripts/arch-baseline.json` 掩盖新问题；消除存量债后顺手收紧基线。

## 验证与维护

本地先通过受影响范围的检查，再提 PR。可用 `scripts/agent-test.sh list`、`scripts/agent-test.sh affected origin/master` 和 [scripts/agent-test.conf](scripts/agent-test.conf) 查看与运行定向范围。`delivery.py verify` 使用 [CI 分流规则](scripts/ci-affected.py) 自动选择范围，所有 worktree 的测试入口共用仓库锁。PR CI 用 `python3 scripts/delivery.py watch` / `status` 或一次受超时限制的查询跟进，避免高频轮询。

| 影响范围 | 命令 | 覆盖 |
|---|---|---|
| 开始修改与模块边界调整 | `scripts/agent-test.sh run arch` | 快速架构、依赖、国际化和文件体量检查 |
| 测试脚本与架构门禁 | `scripts/agent-test.sh run scripts` | 测试入口、CI 分流、打包、架构、规则与交付流程回归 |
| Rust、迁移 | `scripts/agent-test.sh run rust` | 根 Cargo 工作区，可先用 `cargo test -p <crate>` 定位 |
| 桌面 TSX 或原生桥 | `scripts/agent-test.sh run ui` | 依次运行 `nsh check` 和 `nsh test`（同一时间只跑一个 NSH 运行器） |
| Pi、工具或通信协议 | `scripts/agent-test.sh run runtime` | 构建 Pi 并运行 Node 测试，Rust 端同步跑 `rust` |
| Rust 和桌面 | `scripts/agent-test.sh run full` | `rust` 与 `ui`，涉及 Pi 时另跑 `runtime` |

脚本复用成功缓存；强制重跑必须写成 `scripts/agent-test.sh --force run <scope>`，不能把 `--force` 放在 scope 后面。提交排除 `.nsh/`、`target/`、`dist/`、`node_modules/`、密钥和本地数据库；迁移、工具审批、通信协议、宿主鉴权和数据删除须标明人工审核点。公共边界变化同步接口类型、序列化与测试。
