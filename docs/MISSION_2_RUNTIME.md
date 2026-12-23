# Mission 2.0 · Pi SDK 执行接线（真实测试）

## 新增
- `mission/runner.rs`
  - `schedule(forge, state)`：为 `queued` 的 attempt 启动 Pi SDK worker（`shared_runtime` + `create_session` + `prompt_with_images` + 事件流）。
    - 每次 attempt 使用独立 `ToolGateway`：workspace = 项目根目录，`WritePolicy::Allow`、`with_write_scope(task.write_scope)`、sandbox tier = workspace（写范围守卫经 ToolGateway 生效）。
    - 收集 `write_file/edit_file/replace_symbol_body` 的 path 作为 changed_files；记录 `agent.textDelta` 摘要与 `agent.usage` tokens/cost。
    - 完成后 `SubmitAttempt`（范围校验）→ `AcceptAttempt`（合并）→ 再次 `schedule` 解锁下游任务；失败/超时/取消 → `FailAttempt`。
  - `maybe_plan` + `run_planner`：进入 `plan` 阶段且无任务时，启动只读 Pi planner（`WritePolicy::Deny`，过滤写/命令工具），要求输出 JSON 任务 DAG，解析后调用 `AddTasks`；解析失败开 `planner_error` blocking Inbox。
  - `auto_schedule` 仅在 app `/bootstrap` 调用 `runner::enable()` 后启用（单元测试不会误触真实模型）；桌面 API 的 `run_command` / `/mission/fork` 结果会触发 `auto_schedule`。
- UI：`store.ts` 每 2s 刷新处于 running 的当前 Mission 详情（配合 planner/worker/审批状态流转）。

## 真实 Pi 测试（`#[ignore]`）
```bash
cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml real_pi_mission_smoke -- --ignored --nocapture
cargo test --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml real_pi_mission_planner_smoke -- --ignored --nocapture
```
两条测试在临时 data_dir（复制 `~/.forge/pi` 与 `ui-settings.json`）和临时 workspace 中运行真实模型：
- `real_pi_mission_smoke`：预置任务 → 计划审批 → Pi worker 真实写 `hello.txt` → 自动 submit/accept → mission completed。
- `real_pi_mission_planner_smoke`：无任务 → Pi planner 自动生成任务卡 → 计划审批 → Pi worker 写文件 → mission completed。
