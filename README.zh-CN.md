<p align="center"><img src="apps/desktop/ui/icon.png" width="84" alt=""></p>
<h1 align="center">Forge</h1>

<p align="center">
  <strong>面向 macOS 的本地优先编程助手</strong><br>
  <a href="README.md">English</a> · <a href="#构建与测试">快速开始</a> · <a href="#架构">架构</a> · <a href="LICENSE">MIT 许可证</a>
</p>

打开代码仓库，直接提问或交给 Forge 一项修改任务。你可以在同一个窗口里查看工具调用、逐块审阅代码差异、核对测试结果。改动涉及多个模块时，可以创建**团队任务（Mission）**，让多个 Agent 并行处理，再集中审阅。

<table>
  <tr>
    <th width="50%">中文界面（默认）</th>
    <th width="50%">英文界面（English）</th>
  </tr>
  <tr>
    <td><img src=".github/assets/forge-workbench-zh.png" alt="默认中文界面下的 Forge 工作台（示例数据）"></td>
    <td><img src=".github/assets/forge-workbench-en.png" alt="切换到英文界面后的 Forge 工作台（同一示例项目）"></td>
  </tr>
</table>

*截图使用同一个示例项目，品牌色统一为勃艮第酒红（`#8C2B56`），仅界面语言不同。切换方法见[界面语言](#界面语言)。*

## 构建与测试

### 从源码启动

在 macOS 上安装 [Rust 稳定版](https://rustup.rs/)、[Node.js 24](https://nodejs.org/) 和 [pnpm 10](https://pnpm.io/installation)。首次安装 [NSH](https://nsh.dev/) 时，运行下面的命令安装与 CI 一致的版本，并按提示配置 `PATH`。

```sh
curl -fsSL https://nsh.dev/install.sh | NSH_VERSION=v0.12.0 sh
```

复用同一数据目录前请先退出旧版 Forge。启动时会自动升级数据库。[迁移 0034](migrations/0034_mission_leases.sql) 把正在运行的团队任务标记为待恢复，[0035](migrations/0035_mission_merges.sql) 记录待合并变更，[0036](migrations/0036_project_workspaces.sql) 增加目录身份和索引发布标记，[0037](migrations/0037_run_missions.sql) 将协作执行关联到原对话轮次。旧项目首次成功校验目录时会补录身份信息。

```sh
git clone https://github.com/zhuolingzhao007/forge.git
cd forge
pnpm install --frozen-lockfile
pnpm build:runtime
cd apps/desktop/ui
nsh run .
```

### 试跑只读任务

1. **打开项目。** 在新手引导中点「打开项目」，或在输入框下方点「选择项目 → 选择文件夹…」，选中刚克隆的 `forge` 根目录。
2. **配置模型。** 进入「设置 → 模型 → 新增供应商」，填写供应商 ID、Base URL、API 类型和 API Key，模型 ID 每行一个。点「保存供应商」，再选择默认模型。已有 Pi 配置时也可以点「从 Pi 导入」。
3. **切换到只读模式。** 在输入框下方选择「审批 → 只读模式」，禁止本次对话写入文件和执行命令。回到「对话」，发送下面这段话。

   > 只使用文件读取和搜索。从点击发送一条对话消息开始，沿着 `/run` 追踪到启动本次运行的 Rust 服务，按调用顺序列出文件路径和函数名。

可以跟着回答核对三个位置，从前端的 [`startTurn`](apps/desktop/ui/src/state/chat.ts) 到原生桥的 [`start_run`](apps/desktop/ui/ext/ui-native/src/handlers.rs)，再到应用层的 [`PreparedTurn::start`](crates/forge-application/src/execution.rs)。

**审批策略。** 初始配置会自动允许项目内写入和命令执行。希望逐次确认时，在当前对话选择「每次写入前询问」。新对话的默认策略可以在「设置 → 权限与安全」中修改。

### 在同一个任务里协作

在输入框上方选择「自动」「单 Agent」或「多 Agent」。自动模式会在计划审批后检查任务依赖、写入范围和并发限制，满足条件时委派独立任务。单 Agent 由主会话执行，多 Agent 使用所选流程执行后将结果交回主会话。

原对话中可查看协作进度、处理审批、向正在工作的成员发送纠偏指令，也可排队追加问题。后续追问沿用原线程并读取上次协作结果。已有独立团队任务可以从最近任务和任务历史继续打开。

<details>
<summary>运行测试</summary>

构建 Pi 运行时后，从仓库根目录执行以下命令。NSH 命令逐条运行。

```sh
cargo test --workspace --locked
pnpm --filter @forge/pi-runtime test
cd apps/desktop/ui
nsh check
nsh test
```

`nsh test` 覆盖 Rust 原生桥、TypeScript 单元测试和无头界面测试。真实模型测试需单独开启。详见[项目初始化离线验证](apps/desktop/ui/README.md#offline-project-checks)和 [CI 配置](.github/workflows/ci.yml)。

</details>

开发、提交与合并请遵守[贡献流程](CONTRIBUTING.md)：使用功能分支和 PR，等待 CI 门禁通过后合并。

## 工作台

| 入口 | 可以做什么 |
| --- | --- |
| **对话** | 输入 `@` 引用文件或符号，查看工具调用，逐块审阅代码改动。 |
| **团队** | 审阅计划、反馈修改意见，并行执行独立任务。装了 [LayerFS](https://layerfs.ai) 时，每个写任务在独立分支上执行，合并前验证并检查冲突；没装时任务直接写项目目录，没有隔离。 |
| **工程** | 在「代码地图」查找模块依赖，在「Git」查看改动。 |
| **设置** | 添加技能和 stdio MCP 服务器，查看项目记忆。在「上下文与索引」启用 Context Mode 后，可以在本地检索较长的工具输出。 |

### 界面语言

界面默认使用简体中文，同时内置英文。点击左侧栏底部的「设置」、右上角齿轮图标，或按 `Cmd + ,` 打开设置；在「通用」分区的「输入与界面」分组里找到「界面语言」，选择「简体中文」或「English」。

切换后立即生效，并以 `"language": "zh"` 或 `"en"` 保存在 `~/.forge/ui-settings.json` 中，重启应用后保持不变。按钮、标签、弹窗和状态提示会随语言切换；模型回答、代码内容和后端日志保持原文。

### 项目初始化

打开文件夹、选择最近项目或回到旧对话后，Forge 会在本机核对目录、读取规则并在后台建图。建图期间可以直接提问。点输入框下方的项目名 →「项目初始化」，或使用新对话中的项目卡片。打开空目录时，点「描述要创建的项目」可以起草需求。首页的右侧详情面板默认收起，需要看项目目录时点击右上角的面板开关即可展开。

| 需要做什么 | 操作与结果 |
| --- | --- |
| 找回移动后的项目 | 点「重新定位」选择原目录。原路径被其他仓库占用时，点「作为新项目打开」并确认，新项目拥有独立的历史和知识。 |
| 检查模块 | 在「项目结构」选目录，在「开发环境」查看命令、来源、工作目录和缺失工具。「可执行」表示已找到程序，点击「运行验证」就地查看结果；对话里也可在验证卡片上「重新检查」。 |
| 查找定义 | 在「代码图」查看覆盖范围、跳过的文件数和已发布版本，暂停、继续或重建索引。搜索或输入 `@` 时，按路径和行号选择同名定义。内置图增量更新变更文件，根据源码文本推断引用关系。 |
| 核对任务上下文 | 「设置 → 项目记忆 → 最近一次上下文注入」显示实际采用和因预算限制而舍弃的条目。团队成员在各自工作区查询和验证。变更与测试的映射不完整时，验证范围扩大到全部已声明的测试目标。 |
| 使用外部代码图 | 将 `@colbymchenry/codegraph` CLI 1.6.7 加入 `PATH`，选择「代码图 → 外部 CodeGraph」。点「初始化」才会在当前目录创建 `.codegraph/`。Forge 会同步已有索引，外部引擎不可用时回退到内置图。 |

点「项目结构 → AI 解读」才会将项目概览、规则预览、README 摘要和符号位置发给当前模型，生成架构分析草稿。编辑后可点「存入项目知识」供后续任务使用，也可预览追加到 `AGENTS.md` 的差异。验证配置 `.agent/project.toml` 在「开发环境」里编辑。两种文件都要先预览差异，再点「确认写入」。文件有变化时需重新预览。

### 恢复中断的合并

从隔离工作区合并前，Forge 会保存验证过的文件，并记录每个文件的原始版本和目标版本。合并中断后，L0、L1 团队任务等待你点击「继续」，L2 及以上在有合并日志时自动恢复。恢复时会跳过已经写好的文件，只补齐剩余变更。

如果某个文件与两个版本都不符，任务会暂停。先把自己的改动另存，再把冲突文件恢复到原始版本或目标版本，点击「继续」。如需放弃这次合并，点击「停止」，已经写入的文件会保留。旧版提交缺少合并日志时，任务也可能暂停，等待你检查工作区。

### 本地数据与模型访问

默认数据目录为 `~/.forge/`。`forge.db` 保存对话历史和运行状态，`pi/models.json` 和 `pi/auth.json` 分别保存供应商配置和凭据，`ui-settings.json` 保存主题、界面语言和快捷键提示等界面偏好。`projects/<projectId>/` 保存项目偏好，内置图在其中用可重建的 `graph.db` 存放路径、哈希、标识符和符号签名。清空 Context Mode 索引只会清理当前项目的工具输出和文件文本检索缓存。

试用时可在 `apps/desktop/ui` 下执行 `FORGE_DATA_DIR="$(mktemp -d)" nsh run .` 使用临时应用数据目录。编辑文件和外部建图仍作用于所选项目目录。调用模型时，Forge 会把提示词和相关上下文发给你选择的供应商，内容可能包括源代码、项目知识和工具输出。

### 运行打包版本

从 [GitHub Releases](https://github.com/zhuolingzhao007/forge/releases) 下载 `forge-desktop-<version>-macos-arm64.zip`。压缩包内是一个自包含的 `Forge.app`（生产 Pi 运行时和 `resources/` 已放进 `Contents/Resources/`），解压后单独移动到「应用程序」即可使用，不需要把多个目录放在一起。

运行要求与首次打开：

- 需要 Apple Silicon（arm64）Mac、macOS 14+，以及标准位置安装的 Node.js（`/opt/homebrew/bin/node`、`/usr/local/bin/node`、mise/volta/asdf 或 `PATH` 中，推荐 24）。
- CI 包没有使用苹果证书，采用 ad-hoc 自签名（未公证）。首次打开请右键 `Forge.app` →「打开」，或执行 `xattr -dr com.apple.quarantine Forge.app`。
- 可在下载目录执行 `shasum -a 256 -c forge-desktop-<version>-macos-arm64.zip.sha256` 校验完整性。
- LayerFS 为可选项：机器上未安装 `layerfs` 时，写任务直接在项目目录执行，不做槽位隔离。

通过 GitHub Actions 发版（`.github/workflows/ci.yml`）：先在 `Cargo.toml` 中修改 `[workspace.package] version`，合并到 `master` 后推送一致版本的 Tag：

```bash
git tag v0.1.0
git push origin v0.1.0
```

推送 `v*` 标签会自动运行全量测试（`CI gate`），同时并行执行 macOS 打包（ad-hoc 签名、严格签名校验、启动并拉起内置 Pi 运行时的冒烟测试）。只有测试门禁和打包冒烟都通过后才会创建 GitHub Release；Tag 名与 `Cargo.toml` 版本不一致会立即失败。想不发版只测试打包，可在 GitHub 网页 **Actions → CI → Run workflow** 中勾选 **package_macos** 手动运行，完成后下载 `forge-desktop-macos` 构建产物。

## 架构

NSH 桌面端负责交互和当前选择，Rust 负责执行、权限与状态持久化，Node.js 子进程通过 Pi 调用模型。普通对话和团队任务各自管理生命周期，共用工具网关和模型会话执行逻辑。

| 源码入口 | 职责 |
| --- | --- |
| [NSH 状态](apps/desktop/ui/src/state) → [API](apps/desktop/ui/src/api.ts) → [Rust 原生桥](apps/desktop/ui/ext/ui-native/src/lib.rs) | 客户端和测试桩共用[类型化路由表](apps/desktop/ui/README.md#route-contracts)。收到变更通知后增量读取，定期核对其他实例的更新，切换任务后丢弃过期响应。 |
| [对话执行](crates/forge-application/src/execution.rs) | `PreparedTurn` 在同一事务里写入运行记录、对话线程、事件与恢复信息。`RunExecution` 保存最终对话和状态后再通知界面完成。 |
| [团队调度](crates/forge-mission) → [任务执行](crates/forge-mission-runner) | 按依赖调度、执行和审阅任务。[合并执行器](crates/forge-mission-runner/src/runner/merge.rs) 依据日志恢复文件，写入与验收前核对租约和执行记录。 |
| [共享会话](crates/forge-runtime/src/session.rs) ↔ [Pi 适配器](runtime/pi/src/runtime.ts) | `run_prompt_turn` 通过逐行 JSON 与 Pi 通信，按会话和调用标识分发事件。 |
| [工具](crates/forge-tools) · [存储](crates/forge-store) · [数据库迁移](migrations) | 工具网关校验审批、写入范围与文件哈希。存储层把状态变更和对应事件一起提交到 SQLite。 |

## 许可证

Forge 采用 [MIT 许可证](LICENSE)。[文件图标](resources/file-icons/LICENSE)和[改编自 pstack 的内置技能](resources/skills/LICENSE-pstack.txt)保留各自的授权声明。
