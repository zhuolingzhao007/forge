---
name: stack-nsh-ui
description: 本项目 NSH 桌面 UI（apps/desktop/ui 的 TSX + nsh-shadcn 与 ext/ui-native 的 Rust nshm）开发规范与配方。修改
  apps/desktop/ui 下 TSX/Rust 代码时使用。
---

# NSH 桌面 UI 开发规范（本项目）

## 技术栈与位置
- 框架 / 版本：NSH 0.10.1（TSX + Rust），`nsh-shadcn ^0.1.3` 组件库，Rust bridge 在 `apps/desktop/ui/ext/ui-native`（`#[native_module("ui-native")]`）
- 代码位置：入口 `apps/desktop/ui/App.tsx`（`mount(() => <Window id="main"><App/></Window>)`）；状态组合根 `src/store.ts` + 领域切片 `src/state/{core,attachments,chat,team,settings}.ts`；纯逻辑 `src/lib/`；共享 UI `src/ui/{primitives,page,cards,attachments,format}.tsx`；后端边界 `src/api.ts`；类型 `src/types.ts`；页面外壳在 `src/components/`（`TopBar`/`Sidebar`/`RunsView`/`VerifyView`/`KnowledgeView`/`SettingsDialog.tsx`）及功能目录 `src/components/{chat,inspector,settings,team}/`；主题 `theme.json`
- 测试位置与写法：`apps/desktop/ui/tests/unit/*.test.ts`（纯逻辑，直接 `test`/`expect`）、`tests/ui/*.test.tsx`（`openForge(mock)` + headless，桩掉 `ui-native` 的 `ForgeApi.request`）、根目录 `App.test.tsx`（冒烟）；`tests/support/forgeMock.ts` 提供 mock 与 fixture；`nsh test` 2026-12-22 复测可用（冷编译 ~30s，热 ~2-3s），已纳入 `.claude/test-command`

## 本项目的写法（附真实示例）
- 组件：函数组件，props 收 `{ state: AppState }`，`export function ChatPanel(props: { state: AppState })`（`src/components/chat/ChatPanel.tsx`）；页面容器/页头复用 `src/ui/page.tsx`（`PageView`/`PageHeader`/`NoticeBar`/`PageContent`/`PageScroll`）；界面用 `nsh`（`View`/`Text`/`Scroll`/`If`/`Each`/`signal`/`computed`）+ `nsh-shadcn`（`Card`/`Button`/`Badge`/`Dialog`/`Select`/`Input`/`Textarea` 等）
- 样式：8px 网格、语义 token 类名（`bg-background`/`text-muted-foreground`/`border-border`/`bg-card` 等，见 `theme.json` 与 `docs/UI_SPEC.md`）；动态尺寸/滚动用 `style={{ minHeight: 0, flex: 1 }}` + class
- 状态管理：`src/store.ts` 的 `createAppState()` 作组合根，信号与派生选择器在 `src/state/core.ts`，按领域拆 `attachments/chat/team/settings` 切片；组件里 `s.xxx()` 读、`s.xxx.set(...)` 写（新增状态先放 `core.ts` 或对应切片，再在 `store.ts` 显式暴露到 `AppState`）
- 调用后端：统一 `src/api.ts` 的 `api(route, body= {})` → `ForgeApi.request(route, JSON.stringify(body))`，返回解析后的 JSON；不要直接写 `ForgeApi`
- 现有路由：以 `ext/ui-native/src/lib.rs` 的 `handle` match 为准（`/bootstrap`、`/pick_project`、`/open_project`、`/run`、`/cancel`、`/live`、`/events`、`/team/plan`、`/team/start`、`/thread/policy`、`/task/delete` 等；团队路由在 `team.rs`/`handlers.rs`，工程视图在 `engineering.rs`）
- 长任务/轮询：`store.ts` 的 `refreshBootstrap`/定时刷新 `/live` 与 `/bootstrap`；取消走 `/cancel`（`forge-nsh` 侧取消集合）
- Rust 原生模块：`ext/ui-native/src/lib.rs` 的 `ForgeApi::request` 用 `blocking(...)` 包同步逻辑；路由 handler 放 `handle(route, body) -> Result<String, String>`，返回 JSON 字符串
- 原生文件选择：`/pick_project` 直接用 `nsh_core::file_dialog::OpenDialog::folders()` + `pick_paths`

## 配方：在本项目里怎么做
### 新增一个 UI 页面/面板动作
1. 需要数据：先在 `src/types.ts` 加类型，`ext/ui-native/src/lib.rs` 的 `handle` 加路由（必要时调 `Forge` facade）
2. 在 `src/state/<领域>.ts`（如 `chat.ts`/`team.ts`/`settings.ts`）加 signal + 加载/触发函数，再在 `src/store.ts` 的 `createAppState()` 暴露到 `AppState`（参照 `loadRun`/`openProject`/`refreshBootstrap`）
3. 新建或修改 `src/components/Xxx.tsx`，在 `App.tsx` 组装；文案按 `docs/UI_SPEC.md`，中文界面
4. 验证：`cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$PATH" nsh check && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh test`；需要看界面时 `PATH="$HOME/.cargo/bin:$PATH" nsh run .`（TSX 热更新，Rust 改动会重建重启）
5. 改 UI 时补对应测试：纯逻辑放 `tests/unit/`，页面交互放 `tests/ui/`（可访问性用 `testID`，关键输入/按钮要有 `testID`；mock 的 `ForgeApi.request` 用成员键 `"ForgeApi.request"`）

### 用 NSH base 组件做 diff / 只读代码查看
1. API 以 `apps/desktop/ui/.nsh/types/nsh/base.d.ts` 为准：先 grep `interface XxxProps` / `export declare const Xxx`，再查本 skill 与 `docs/UI_SPEC.md`；**不要读 `~/.cargo/registry` 下的 `nsh-base`/`nsh-core` crate 源码**（确需核对边界行为时只读单个相关函数，读完即停）。
2. `DiffView`（`nsh/base`）：`patch` 接 unified diff（`--- path\n+++ path\n@@ … @@`，兼容 `git diff` 格式；设置了 `oldValue`/`newValue` 时不用 `patch`）、`oldValue`/`newValue`、`language`、`layout`（默认并排，统一视图用 `"unified"`）、`inline`（`"wordAlt"`/`"word"`/`"char"`/`"none"`）、`contextLines`（默认 3）；`ref: DiffViewRef` 有 `hunks()`、`stats()`、`goToHunk(i)`、`expand()`、`collapseAll()`。
3. `Editor`（`nsh/base`）：`value`、`readOnly`、`language`（名称/扩展名/文件名均可）、`decorations`；`ref: EditorRef` 有 `value()`、`setValue`、`scrollToLine(line)`。
4. `EditorDecoration`：`range` 为 `{ start: EditorPosition, end: EditorPosition }`（`line` 从 0，`column` 为行内 UTF-16 code unit 偏移）；`lineClass` 作用于 range 覆盖行的整行背景，`gutter` 在行号前标色条，`overviewRuler` 在右侧概览条标记；空 range 表示两行边界（删除行）。

### 给 Rust bridge 加路由
1. `ext/ui-native/src/lib.rs`：`handle` 的 `match route` 加分支 → 解析 body JSON → 调 `Forge::open(&default_data_dir())` 的已有服务或新服务
2. 错误用 `Err(String)` 返回，前端 `api()` 会 reject 到 `try/catch`
3. `nsh check` 确认 nshm 重新生成类型声明（`.nsh/types/ui-native.d.ts`）
4. 同步 `src/api.ts`/`store.ts` 的类型与调用

## 禁忌与坑
- **`nsh test` 2026-12-22 复测已恢复正常**（之前记录的挂起未复现；热跑 ~2s、冷编译 ~30s）。测试文件在 `tests/` 下用 `openForge(mock)` 隔离后端，不要用真实 `~/.forge` 数据；同一时间只跑一个 nsh test（共享 `.nsh` 缓存，走 `scripts/agent-test.sh` 串行锁）
- `.nsh/` 是生成目录（runner 源码/类型/产物），不要手改
- `apps/desktop/ui` 不在根 Cargo workspace；构建统一用 `nsh`，cargo 只通过 nsh 间接使用（`PATH="$HOME/.cargo/bin:$PATH"` 用缓存版 cargo）
- `ext/ui-native` 的依赖版本跟随本机 `nsh` 0.10.1，不要随意升级 nsh-* 或改成路径依赖
- TSX 组件里不要做阻塞 IO / 直接读文件系统；全部走 Rust bridge
- 不要修改 `theme.json` 的语义 token 名（各组件已用类名引用）
- 不要绕过 `ForgeApi` 的 JSON 边界直接加新的导出函数（单边界便于校验与测试）
- 当前 UI 的 `docs/UI_SPEC.md` 里列有尚未实现项，不要把它们当成已存在功能引用

## 关键实践（该技术栈容易出错的点，≤ 8 条）
- NSH 条件渲染用 `<If when={...}>`，列表用 `<Each of={...} key="index">`，不要用 `&&` 直接短路（参见 `ChatPanel.tsx`）
- 组件可滚动区必须 `minHeight: 0` / `minWidth: 0`，否则 flex 溢出（`CardContent style={{ flex:1, minHeight:0 }}`）
- signal 读值要调用 `s.x()`，`If`/`Each` 内闭包用函数取值（`each` 的 `(line) => ...`）
- 对话框开关状态收在 `store.ts`（`settingsOpen`），`Dialog open={...} onOpenChange={...}` 双向绑定
- 文本输入/发送：Enter 发送、Shift+Enter 换行；运行中按钮变停止（`docs/UI_SPEC.md` 交互规则）
- 错误文本给原因和下一步动作，不要直接展示原始 JSON（原始事件放诊断区）
- TSX 改动后先 `nsh check`；Rust/桥接改动后 `nsh check` 再 `nsh run .` 观察重建输出

## 经验规则（由 /retro 根据实际运行自动追加，每条注明日期和依据）
- [2026-12-21 ×1] 仅 macOS 原生宿主（`nsh run .`），没有 web 目标：`ext/ui-native` 依赖 tokio/SQLite 无法编译到 wasm，不要用 `nsh run --target web` 或为 web 端改兼容；端到端验证用 `nsh run .` + `nsh test --attach`（`docs/UI_SPEC.md` 已写明）。来源：thunder 会话（用户确认「有 macOS 端、没有 web 端」）
- [2026-12-21 ×1] NSH base 组件（DiffView/Editor/Dialog 等）API 先查 `.nsh/types/nsh/base.d.ts` + 本 skill + `docs/UI_SPEC.md`；不要读 `~/.cargo/registry` 的 `nsh-*` crate 源码；派审查/探索子 agent 时同样写明来源与调用次数上限。来源：thunder 5fc39434（review:nsh 跑 51 分钟、319 次 Bash + 56 次 Read 大量翻 crate 源码未收敛；用户「为什么会去看nsh的源码？让你看文档，看skill就知道怎么用」）
- [2026-12-21 ×1] 界面截图验证：先裁到目标窗口并压到 ≤1000px 宽 / ≤150KB 再 Read，迭代中不要反复读全屏大图（单张 base64 300–900KB）。来源：thunder 5fc39434（77 张截图共 29.7MB base64，上下文 92 万 token，用户「700kde 会话内容？你在干什么」）
- [2026-12-22 ×1] 行内高亮/动态样式不要把条件分支写成 `Each` 行里两个不同 `<Text>`（复用行不随信号刷新，首个 token 不上色）；在同一个 `<Text>` 上用响应式 style 绑定 `color`/`backgroundColor`（函数取值），改完用真实窗口截图确认并覆盖首/尾/单 token 边界。来源：thunder a7c77aa6（首个 `/compact` 不上色，用户「但是我还是没看到啊」，修复见 `a032fac`）
