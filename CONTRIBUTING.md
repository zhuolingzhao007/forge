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

## 提交与 PR

只暂存本次任务的具体路径或差异块，检查 `git diff --cached` 与 `git diff --cached --check` 后提交，保留无关改动。提交标题沿用 `type(scope): summary`。

推送当前功能分支并创建以 `master` 为目标的 PR，写清行为变化、CI 结果和未覆盖项。本地未运行测试时如实说明，不将尚未完成的 CI 写成通过。用户只说“提交”时，表示提交当前功能分支，不表示向 `master` 直推或直接合并。

## 通过 CI 后合并

[PR CI](.github/workflows/ci.yml) 自动验证功能分支与 `master` 合并后的代码。只有最新提交的 `CI gate` 通过，且其依赖的 Rust、Pi runtime、Desktop UI 检查全部为 `success`，才可合并；失败、取消或跳过均不算通过。

新增提交后重新等待检查。分支落后于 `master` 时，先同步最新 `origin/master`、处理冲突，再等待新的 CI 结果，不能使用旧提交的绿灯。

用户要求合并时，沿 PR 完成上述检查后再合并。遇到失败应修复后重验，不得用 `--admin` 或临时放宽保护绕过门禁。此流程不额外要求审批人数，也不默认开启自动合并。
