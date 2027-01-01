# 项目目标

决策规则由 [AGENTS.md](../AGENTS.md) 维护；本文件只记录成功标准和验证入口。任务按实际影响选择目标，无需为无关改动引用 ID。

当前证据是已有源码和测试断言，不代表本轮已运行通过，也不代表生产故障率为零。性能目标必须先固定输入、环境和测量方法，记录基线后再设阈值。

## G-UI-ISOLATION：旧响应不覆盖当前视图

- 入口：用户切换任务、项目或视图；涉及 [live.ts](../apps/desktop/ui/src/state/live.ts) 和 [graph.ts](../apps/desktop/ui/src/state/graph.ts)。
- 验收：后发请求先返回后，旧响应不能覆盖新结果或错误结束当前任务；切换项目后清理旧项目状态并加载新数据；取消切换保留原状态。
- 当前证据：[taskSync.test.tsx](../apps/desktop/ui/tests/ui/taskSync.test.tsx) 的 `out-of-order live responses and old views cannot replace the newest frame` 覆盖乱序和旧视图响应；[shell.test.tsx](../apps/desktop/ui/tests/ui/shell.test.tsx) 的 `cancel preserves graph state and switching projects resets the query and reloads symbols` 覆盖取消与成功切换。
- 验证：`scripts/agent-test.sh run ui`。
- 未覆盖：上述用例分别使用受控响应和 Mock 路由；不能替代真实宿主中跨项目并发请求的验收。

## G-COMPLETION-CONSISTENCY：完成结果一致提交，保存失败可见

- 入口：一次对话执行结束，经 [chat_run.rs](../apps/desktop/ui/ext/ui-native/src/chat_run.rs)、[execution.rs](../crates/forge-application/src/execution.rs) 到 [resume.rs](../crates/forge-store/src/resume.rs) 提交结果。
- 验收：答案、终态、事件、checkpoint 和恢复游标在同一事务提交；任一步失败时不留下部分完成结果。保存失败时，通过 `saveFailed` 保留已生成内容并显示错误，不能将其呈现为保存成功。
- 当前证据：[resume_tests.rs](../crates/forge-store/src/resume_tests.rs) 的 `execution_start_and_finish_roll_back_if_the_resume_write_fails` 使用内存 SQLite 和 trigger 注入失败，检查运行状态、事件游标和 checkpoint 回滚；[lib_tests.rs](../apps/desktop/ui/ext/ui-native/src/lib_tests.rs) 的 `live_poll_filters_snapshots_and_repeats_terminal_frames` 检查 `saveFailed` 输出；[chat.test.tsx](../apps/desktop/ui/tests/ui/chat.test.tsx) 的 `handles a failed save independently of the status text` 检查错误、未保存文本及重新打开后的表现。
- 验证：`cargo test -p forge-store execution_start_and_finish_roll_back_if_the_resume_write_fails`；`scripts/agent-test.sh run ui`。
- 未覆盖：现有证据分别覆盖存储事务、桥接字段和 Mock 界面；真实宿主中从磁盘写入失败到界面提示的整条链路，以及进程崩溃后的实际落盘恢复，仍需专项验收。

## G-HOST-RESTART：重启后重新建立同步基线

- 入口：宿主重启使同步 `epoch` 改变，[live.ts](../apps/desktop/ui/src/state/live.ts) 再次读取活跃任务。
- 验收：不同 `epoch` 的 revision 不直接比较；新宿主的较小 revision 可以成为新基线。首次读取失败后仍需清除旧 revision 条件重试，仅在成功应用响应后恢复增量读取。
- 当前证据：[taskSync.test.tsx](../apps/desktop/ui/tests/ui/taskSync.test.tsx) 的 `out-of-order live responses and old views cannot replace the newest frame` 覆盖新宿主 revision 从 9 变为 1；`a new selection detects a restart and retries a failed live baseline without old revisions` 检查失败重试继续使用空 `since`，成功后才发送新基线。
- 验证：`scripts/agent-test.sh run ui`。
- 未覆盖：现有用例直接控制 epoch 和响应；真实进程重启、断连再连接及持久化恢复的联动，仍需在宿主中验证。
