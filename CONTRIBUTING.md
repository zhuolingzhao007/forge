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

默认流程是：本地修改代码和相关测试 → 推送功能分支 → 创建 PR → 由 CI 验证 → 检查通过后合并。本地审阅差异，不默认运行构建、类型检查或测试，也不把本地测试通过作为提 PR 的前置条件。

CI 失败时，先查看失败日志，在当前分支修复并推送，由新的 CI 运行验证。只有用户明确要求本地复现或排障时，才按 [README](README.md#build--test) 及[桌面测试说明](apps/desktop/ui/README.md#tests)运行所需的最小命令；同一时间只运行一个 NSH 运行器。需要提交的生成产物仍须更新，只执行生成所需的命令。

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

- 按仓库默认流程由 PR CI 验证；需要本地复现或排障时运行 `scripts/agent-test.sh run ui`（执行 `nsh check` 与 `nsh test`，同一时间只跑一个 NSH 运行器）。
- `tests/unit/i18n.test.ts` 校验中英文 key 集一致、英文非空、`{placeholder}` 一一对应及复数选择。`tests/ui/i18n.test.tsx` 通过真实设置按钮切换中英文验证即时刷新与持久化，并以 `language: "en"` 巡检全部主导航页面和设置页签，断言无中文界面残留（语言名除外）且无泄漏的 key。改动界面文案时同步更新对应测试断言（断言显示文本时通过 `t(...)` 取值）。

## 提交与 PR

只暂存本次任务的具体路径或差异块，检查 `git diff --cached` 与 `git diff --cached --check` 后提交，保留无关改动。提交标题沿用 `type(scope): summary`。

推送当前功能分支并创建以 `master` 为目标的 PR，写清行为变化、CI 结果和未覆盖项。本地未运行测试时如实说明，不将尚未完成的 CI 写成通过。用户只说“提交”时，表示提交当前功能分支，不表示向 `master` 直推或直接合并。

## 通过 CI 后合并

[PR CI](.github/workflows/ci.yml) 自动验证功能分支与 `master` 合并后的代码。只有最新提交的 `CI gate` 通过，且其依赖的 Rust、Pi runtime、Desktop UI 检查全部为 `success`，才可合并；失败、取消或跳过均不算通过。

**纯文档改动例外**：当 PR 相对 `master` 的全部变更文件仅为非 `.github/` 目录下的 Markdown（`.md` / `.markdown`）文件时，CI 的 `Classify changes` 判定为纯文档改动，跳过 Rust、Pi runtime 与 Desktop UI 测试任务，`CI gate` 汇总后直接通过。这类 PR 走人工审阅文档差异后合并即可，不要求测试任务绿灯，也不因此放宽代码门禁。混合改动（文档 + 任意代码、工作流或脚本文件）、标签推送、merge queue 与手动触发一律仍要求全部测试通过。

新增提交后重新等待检查。分支落后于 `master` 时，先同步最新 `origin/master`、处理冲突，再等待新的 CI 结果，不能使用旧提交的绿灯。

用户要求合并时，沿 PR 完成上述检查后再合并。遇到失败应修复后重验，不得用 `--admin` 或临时放宽保护绕过门禁。此流程不额外要求审批人数，也不默认开启自动合并。
