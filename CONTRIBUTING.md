# 开发与合并流程

所有改动都在功能分支开发，通过 Pull Request 合入默认分支 `master`。不要直接在 `master` 提交或推送；管理员同样遵守。

## 开始任务

先检查 `git status --short`，再从最新的 `origin/master` 创建 `feat/`、`fix/` 或 `chore/` 分支。工作区干净时可执行：

```sh
git fetch origin
git switch -c feat/task-name origin/master
```

如果工作区已有在途改动，保留它们并创建独立 worktree；不要 stash、reset、覆盖或清理其他任务的文件：

```sh
git fetch origin
git worktree add -b feat/task-name ../forge-task-name origin/master
```

默认流程为本地修改代码和相关测试 → 本地通过静态门禁与受影响范围的构建和测试 → 提交并推送功能分支 → 创建 PR → CI 复核 → 用户要求合并后执行合并。

`python3 scripts/delivery.py verify` 先同步远端引用、检查分支包含当前主线，再执行 `git diff --check`、架构门禁与受影响测试。测试范围复用 CI 分流规则，涉及脚本或 OMP 扩展时额外运行脚本回归。验证记录包含源码摘要、主线 SHA 和每条命令的日志，保存在 Git 公共目录的 `forge-delivery/` 下。**必须在本地 `verify` 通过后再提交、再推送，不能把 CI 当成第一轮测试**；禁止绕过验证记录直接 `git push` 或 `gh pr create`。源码或提交内容变化（含提交钩子改写文件）后重新验证，提交源码指纹与验证记录一致时可沿用。

本地或 CI 失败时，先查看日志，在当前分支修复并通过本地验证后再推送。构建与测试命令见 [README](README.md#build--test) 和[桌面测试说明](apps/desktop/ui/README.md#tests)。同一仓库的 worktree 共用测试锁，依次运行 NSH 检查。需要提交的生成产物一并更新。

## 界面文案与国际化

桌面端界面文案走 `apps/desktop/ui/src/i18n/` 的语义 key，不把中文原文当 key，也不在组件里直接硬编码中文显示字符串。默认语言为 `zh`，可选 `en`；设置保存在原生桥的 `ui-settings.json` 的 `language` 字段（`"zh"` / `"en"`，非法或缺失值回退为 `zh`）。

**词典结构**

- 词典按语言和命名空间拆分：`src/i18n/locales/zh/<ns>.ts` 与 `src/i18n/locales/en/<ns>.ts`（键是完整的点分 key，如 `"settings.general"`、`"mission.statusCompleted"`）。顶层 `zh.ts` / `en.ts` 汇总各命名空间。
- 每个英文模块声明为 `Record<keyof typeof <ns>Zh, string>`，顶层 `en` 声明为 `Record<keyof typeof zh, string>`，因此漏加、多加英文 key 或重复 key 都会让 `nsh check` 直接报错。新增词条时同时补 `zh` 和 `en` 两个文件；新命名空间文件还需在 `zh.ts` 与 `en.ts` 各加一行导入和展开。现有命名空间见 `src/i18n/locales/zh.ts`（`common`、`action`、`status`、`time`、`nav`、`settings`、`mission`、`chat`、`git`、`verify`、`graph`、`evolution`、`knowledge`、`skills` 等），优先复用已有命名空间和词条，避免同义词重复建 key。
- key 用稳定的英文语义命名（`namespace.camelCaseName` 或 `namespace.section.camelCaseName`），用点分前缀表达用途：按钮/动作优先 `action.*`，状态徽章优先 `status.*`，相对时间优先 `time.*`。同一中文在不同语境含义不同时拆成不同 key（如 `common.close` 为 Close，设置里的关闭状态用对应 off 词条），不要靠大小写片段拼句子。

**调用与类型规则**

- 调用 `import { t, msgKey, type MessageKey } from "<相对路径>/i18n";` 中的 `t(key, params?)`。`t` 只接受 `MessageKey`（词典全部 key 的联合类型），写错 key 或传入普通 `string` 会在 `nsh check` 报错。
- `t` 内部读取响应式 locale 信号，只在 JSX 表达式 `{t("...")}`、prop 值 `label={t("...")}`、`() => ...` getter、辅助函数体内或事件处理器中调用。禁止在模块顶层执行 `t(...)` 或赋给常量（否则启动后切换语言不会刷新，旧草稿常量会定格在启动语言）。
- 插值使用 `{name}` 占位符：`t("some.key", { name: value })`。传 `{ count }` 或 `{ n }` 时会按 CLDR 规则选择 `_one` / `_other` 后缀词条（英文区分单复数；中文两个后缀词条在词典中写相同原文，通过 `t` 的 `count`/`n` 互为别名插值）。
- 选项/标签常量表（如 `STATUS_LABELS`、下拉选项）存 `MessageKey` 值：数组/对象属性写 `label: msgKey("...")`，`Record<string, string>` 映射表把标注改为 `Record<string, MessageKey>`，字段类型写 `MessageKey`；渲染处用 `{t(item.label)}`。已返回本地化 `string` 的辅助函数（内部已调用 `t`）直接渲染结果，不要再套一层 `t()`。
- `src/ui/primitives.tsx` 里的 `FormSelect`、`ChoiceGroup`、`SegmentedChoice` 接收**已翻译的普通字符串**，调用方在 JSX 里用 `.map((o) => ({ ...o, label: t(o.label) }))` 或 `t(o.title)` 传入；设置布局组件（`settings/parts.tsx`）同理。

**不要翻译的内容**

- 逻辑判断值与协议字段：`===` 比较的枚举、后端状态码、API 请求字段、`switch` 分支、`testID`、图标名、CSS 类名、存储键、路由名、搜索过滤用的稳定 `id`、后端 trace 文本匹配串。比较时必须比较稳定的代码/枚举值，绝不拿翻译后的 label 做相等判断。
- 发给模型的提示词模板、用户数据（对话标题、知识条目名、模型 ID）、品牌与协议专有名词（`Git`、`GitHub`、`OpenAI Responses` 等）、语言名自身（语言选项保持「简体中文」「English」，代码预览代码块保持代码与英文注释）。
- 后端 Rust 服务返回的诊断、错误日志与模型输出按原文展示；前端自己写的提示前缀、按钮、空态、弹窗说明必须走 `t()`。

**验证**

- 提 PR 前运行 `scripts/agent-test.sh run ui`，依次执行 `nsh check` 与 `nsh test`，再由 PR CI 复核。
- `tests/unit/i18n.test.ts` 校验中英文 key 集一致、英文非空、`{placeholder}` 一一对应及复数选择。`tests/ui/i18n.test.tsx` 通过真实设置按钮切换中英文验证即时刷新与持久化，并以 `language: "en"` 巡检全部主导航页面和设置页签，断言无中文界面残留（语言名除外）且无泄漏的 key。改动界面文案时同步更新对应测试断言（断言显示文本时通过 `t(...)` 取值）。

## 提交与 PR

先运行 `python3 scripts/delivery.py verify` 并确认通过；只暂存本次任务的具体路径或差异块，检查 `git diff --cached` 与 `git diff --cached --check` 后提交，保留无关改动。提交标题沿用 `type(scope): summary`。

本地验证通过后，推送当前功能分支并创建以 `master` 为目标的 PR，写清行为变化、本地验证结果、CI 状态和未覆盖项。用户只说“提交”时，表示提交当前功能分支。合并按下节的授权与检查要求执行。

交付工具通过以下命令保存和恢复当前任务的进度。PR 正文使用仓库外的文件，便于保持工作区整洁。

```sh
python3 scripts/delivery.py verify
git add <task-paths>
git diff --cached
git commit -m "type(scope): summary"
python3 scripts/delivery.py publish --title "type(scope): summary" --body-file /tmp/forge-pr.md
python3 scripts/delivery.py watch
```

`publish` 核对当前源码与成功的本地验证记录，再推送固定提交并创建或复用 PR。`status` 读取进度，`watch` 每次等待最多 55 秒并返回状态，后续可继续调用。CI 状态按当前 PR 提交、工作流和重跑次数核对，失败时保存日志。

OMP 自动加载 [.omp/extensions/forge-delivery.js](.omp/extensions/forge-delivery.js)，提供 `forge_delivery` 工具及 `/forge-delivery verify`、`/forge-delivery status`、`/forge-delivery watch`。验证与等待通过 OMP 后台任务执行，完成后由 `wait` 收取结果。已有会话通过 `/reload` 加载扩展。

用户授权当前任务合并或清理后，分别用 `track --pr <number> --merge`、`track --pr <number> --cleanup` 记录。`watch` 在获准合并且门禁通过时执行合并。清理时从另一个 worktree 调用 `cleanup --pr <number>`，核对已合并状态、分支提交、工作区与占用进程后清理该任务的 worktree 和分支。

## 通过 CI 后合并

[PR CI](.github/workflows/ci.yml) 自动验证功能分支与 `master` 合并后的代码。合并前要求最新提交的 `CI gate` 为 `success`，且失败、取消、超时均不允许合并（未被本次分流选中的任务除外，见下）。

### PR 按受影响范围跑测试 + 全量兜底

PR 的 CI 由 `Classify changes`（`scripts/ci-affected.py`）按 `merge-base...head` 变更文件选择要跑的测试任务，`CI gate` 始终运行：被选中运行的任务结果必须是 `success`；明确未被选中的任务结果必须是 `skipped`；如果该跑的任务被跳过、失败或取消，`CI gate` 直接判失败。分支保护要求的 `CI gate` 名称不变，因此无需管理员修改分支保护规则。

当前路径到任务的映射（规则与依赖说明见 `scripts/ci-affected.py` 顶部注释，改规则必须同步 `scripts/ci-affected.test.py`）：

| PR 改动路径 | `Rust workspace` | `Pi runtime` | `Desktop UI` |
| --- | --- | --- | --- |
| 仅文档（`.github/` 外的 `.md` / `.markdown`）或文档图片（`docs/`、`.github/assets/` 下的图片） | 跳过 | 跳过 | 跳过（人工审阅合并） |
| 仅 `apps/desktop/ui/**`（前端 TSX、独立 Cargo 的 `ext/ui-native` 原生桥） | 跳过 | 跳过 | 运行 |
| `crates/**`（根 Cargo 工作区库；`ext/ui-native` path 依赖它们，必须同步编译测试桥） | 运行 | 跳过 | 运行 |
| `crates/forge-protocol/`、`forge-runtime/`、`forge-tools/` | 运行 | 运行 | 运行 |
| `runtime/pi/**` | 运行 | 运行 | 跳过 |
| `migrations/**`、`resources/**`、`Cargo.toml`、`Cargo.lock` | 运行 | 跳过 | 运行 |
| CI 工作流、`scripts/**`、根 `package.json` / `pnpm-lock.yaml` 或无法识别的路径 | 运行（保守全跑） | 运行 | 运行 |

**始终跑全量的场景**：push 到 `master` / `main`、标签推送、`merge_group`（合并队列）、手动触发（`workflow_dispatch`），以及每周定时全量回归（`.github/workflows/ci.yml` 的 `schedule`，cron 为 `0 18 * * 0`，即北京时间每周一 02:00）。GitHub 定时任务在默认分支最新提交上运行，高负载时可能延迟几分钟启动；定时任务失败时 GitHub 会自动向仓库维护者发送失败通知。这样即使 PR 路径映射漏了跨模块影响，合并到主干和每周全量也会捕获。

`Classify changes` 每次运行都会先执行 `python3 scripts/ci-affected.test.py` 与 `bash scripts/agent-test.test.sh`（对应 `scripts/agent-test.sh run scripts`），确保分流脚本与测试入口本身在每次 CI 中都被验证。GitHub 运行摘要页（Summary）会列出本次选中的任务及原因。

### Tag 发版与 macOS 打包

Tag 发版集成在 [CI](.github/workflows/ci.yml) 中（无独立 `package.yml`）：

- 先更新 `Cargo.toml` 的 `[workspace.package] version` 并合并到 `master`，再推送同版本 Tag（如 `v0.1.0`）。`package` 任务在编译前执行 `scripts/package-desktop.py check-version --tag ...` 校验两者一致。
- 推送 `v*` 标签会强制跑全量测试矩阵，同时并行运行 `package` 任务（macOS arm64、`nsh package` + 内置 Pi 生产运行时与 `resources/`、无证书 ad-hoc 签名、`codesign --verify --deep --strict`、解压启动冒烟测试）。
- `release` 任务 `needs: [gate, package]`，且 `permissions.contents: write` 只授予该任务；测试或打包冒烟任一失败都不会发布 Release。重复运行同一 Tag 的 `release` 任务时只覆盖上传产物，不会误删重建 Release。
- 手动验证打包：在 Actions 中手动运行 CI，勾选 `package_macos`，只会构建并上传 `forge-desktop-macos` artifact（14 天保留），不创建 Release。
- 打包 staging、符号链接清理（剔除 `pnpm deploy` 遗留的指向构建机路径的自引用链接，否则 `codesign` 报 ENOENT）、签名与冒烟逻辑集中在 `scripts/package-desktop.py`，单测 `scripts/package-desktop.test.py` 在 `changes` 任务和本地 `scripts/agent-test.sh run scripts` 中运行。

新增提交后重新等待检查。分支落后于 `master` 时，先同步最新 `origin/master`、处理冲突，再等待新的 CI 结果，不能使用旧提交的绿灯。

用户要求合并时，沿 PR 完成上述检查后再合并。遇到失败应修复后重验，不得用 `--admin` 或临时放宽保护绕过门禁。此流程不额外要求审批人数，也不默认开启自动合并。
