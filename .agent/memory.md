# 项目记忆

由 `/remember` 和 `/retro` 自动维护，所有 agent 开工前都会读。控制在 60 条以内。
格式：`- [日期 ×验证次数] 规则。来源：…`

## 命令与环境

- [2026-12-19 ×1] 测试命令：`PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" cargo test --workspace && (cd apps/desktop/ui && PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH" nsh check)`（Rust 58 tests 通过 ~30s；nsh check ~45s）。来源：project-setup
- [2026-12-19 ×1] Rust 构建统一用缓存版 Cargo：`PATH="$HOME/.cargo/bin:$PATH"`（共享 `~/.cargo/targets`，系统 `/opt/homebrew/bin/cargo` 不走共享缓存）。来源：project-setup / README
- [2026-12-19 ×1] 跑 `forge doctor` / 任何 Pi 运行前先 `pnpm install --frozen-lockfile && pnpm build:runtime`，否则缺 `runtime/pi/dist/main.js`。来源：project-setup
- [2026-12-19 ×1] `nsh` 位于 `~/.local/bin/nsh`（0.10.1）；`nsh test` 无头测试在本机会一直挂起超时，不要把它放进测试命令；UI 校验用 `cd apps/desktop/ui && nsh check`。来源：project-setup 实测 + README
- [2026-12-19 ×1] `apps/desktop/ui` 不在根 Cargo workspace（`exclude`），不要从根 `cargo test` 期望覆盖它；它由 `nsh` 独立构建，nshm 在 `ext/ui-native`。来源：project-setup
- [2026-12-19 ×1] 测试加速：`scripts/agent-test.sh`（scope `full`/`rust`/`ui`/`runtime`，带成功缓存 + 全局锁；自动启用 `sccache`）；`AGENT_TEST_NO_LOCK=1` 可跳过锁。来源：project-setup
- [2026-12-20 ×1] 实测模型：`magpie::mistral/deepseek-v4-1-flash-1017`（`mistral/mistral-5-flash` 备选）通过 `~/.forge/ui-settings.json` 记忆为默认模型，CLI `forge run/team` 未传 `--provider/--model` 时读取该文件；免费模型易排队/限流/乱传工具参数，优先用 Mistral。来源：sanguo run11 + team1
- [2026-12-20 ×1] CLI `forge team` 的 worker 日志现在包含 started（deps/scope/resources）、工具参数摘要、usage in/out、结束 metrics（elapsed_ms/requests/max_in/total_in/total_out）；交接摘要取最后一次工具调用后的模型文本（`pick_worker_summary`）。共享工作区的 swift build/test 任务用 `heavy_build` 资源串行是预期；4 任务 sanguo team 实测约 162s、53 次请求、总输入 ~119k tokens。来源：sanguo team2 监控
- [2026-12-20 ×1] Team 任务可在 plan 指定 `"isolation": "worktree"`（CLI 与桌面 planner/submit_plan 均支持）：Forge 建 detached worktree、把主工作区未提交状态冻结为临时 base commit，成功后把变更文件拷回主工作区并移除 worktree；并行构建任务应省略 `heavy_build` 资源。来源：sanguo 克隆 worktree 实测（2 任务并行 + 最终 L2 共 79s）

## 架构与约定

- [2026-12-19 ×1] Rust 是唯一状态/策略所有者，工具调用一律经 `ToolGateway`；Pi（`runtime/pi`）只通过 NDJSON JSON-RPC over stdio 通信，allowlist 以 `forge_tools::TOOL_NAMES` 为准（含 source tools：inspect_file/read_files/read_ranges/query_json/get_file_outline/read_symbols/get_public_api/read_reference 等）。来源：project-setup / docs/RUNTIME_PROTOCOL.md
- [2026-12-19 ×1] UI 与后端唯一 JSON 边界：`apps/desktop/ui/src/api.ts` → `ui-native` `ForgeApi.request(route, body)`；新增功能先在 Rust 侧加路由/服务，再在 `src/store.ts` 加 signal 与组件。来源：project-setup
- [2026-12-19 ×1] SQLite 迁移在 `migrations/NNNN_*.sql`，需在 `crates/forge-store/src/lib.rs` 的 `MIGRATIONS` 注册；只能新增不能改已有文件（当前 21 个迁移已应用：0001–0005、0007–0022，0006 为历史空缺）。来源：project-setup / Forge 2.0 / Advanced rounds
- [2026-12-19 ×1] 代码检索用 codegraph（索引已在 `.codegraph/`：55 文件 / 1155 节点；合并或切分支后先 `codegraph sync`）。来源：project-setup
- [2026-12-20 ×1] Execution Engine 2.0：`forge-environment`（进程 supervisor/journal+reconcile、跨进程资源协调 `FORGE_LOCK_DIR`、references/preflight）与 `forge-intelligence`（facts/contracts/probes/worker pool/model router 等）；`forge run profile|critical-path|waste|tools|timeline|compare <uuid-run-id> [--json]`，`forge inspect` 含模型/缓存/浪费指标；worker 会话复用可用 `FORGE_REUSE_WORKERS=0` 或 `[execution] reuse_workers=false` 关闭。详见 `docs/EXECUTION_ENGINE.md`。来源：Execution Engine 2.0 重构
- [2026-12-20 ×1] Forge 2.0 增量实现：新 crate `forge-artifacts`（BLAKE3 CAS，`$FORGE_DATA_DIR/objects/b3/...`）与 `forge-codegraph`（本地符号/引用/影响）；`forge-application` 新增 agents/attachments/conversations/teams/team_selection/collaboration 模块；迁移 0012–0016（agents/conversations/artifacts/teams/team_collab）。`Forge::open` 会幂等写入 6 个 builtin agent（`builtin:general|implementer|reviewer|rust-engineer|nsh-engineer|ui-designer`，短别名自动解析）。`forge team` 首参为子命令词（list/create/instantiate/ask/recommend…）走 Team Builder，`--plan` 仍走原执行器。详见 `docs/FORGE_2_0.md`。来源：Forge 2.0 重构

## 踩过的坑

- [2026-12-19 ×1] README 里写 `cargo test` 23/44 tests 已过时，实际当前 58 tests 全绿。来源：project-setup
- [2026-12-19 ×1] 项目没有任何 lint 配置（无 eslint/ruff/clippy 配置）；类型/编译检查即 `cargo check` + `nsh check`。来源：project-setup
- [2026-12-19 ×1] 仓库没有 `.env` / `.env.example` 或测试用本地配置文件；测试都用临时目录（`--data-dir /tmp/...`）。来源：project-setup
- [2026-12-20 ×1] Pi SDK 的 tool result `details` 只给 UI、不发给模型：模型需要看到的值（如 read_file 的 BLAKE3 `sha256`）必须拼进 content text；`runtime.ts` bridgeTool 已在正文末尾追加 `[metadata] {...}` 行。来源：sanguo dogfooding run10（模型一直传 placeholder hash）

- [2026-12-20 ×1] `magpie::mistral/deepseek-v4-1-flash-1017` 触发 OpenRouter 免费日限额 429 时切到 `--provider magpie --model mistral/mistral-5-flash`（`~/.forge/ui-settings.json` 已改为它）；Mistral 5 Flash 做多文件移植稳定但单次输出大、耗时较长。来源：sanguo NSH 重构 t1–t6
- [2026-12-20 ×1] Forge `read_file` 已改为同时按 500 行与 16000 字符截断（`charCapped`/`nextOffset`），否则读取单行 minified JSON（如 baye_data.json 285KB）会一次灌入十几万 token；`forge team` 对 implement 任务若无成功 `write_file/edit_file` 会判失败，防止 worker 空谈假成功。来源：sanguo 重构 t1 空转排查
- [2026-12-20 ×1] `forge team` 的 worktree 隔离只复制 tracked+未忽略 untracked 文件；gitignored 的参考源码需在 `.agent/project.toml` 声明 `[[references]] id/path/access=read_only`，preflight 校验、worktree 自动 symlink 声明路径并通过 `read_reference` 只读访问（旧的“手动复制 .ref”做法已过时）。来源：sanguo t2/t5 + Execution Engine 2.0
- [2026-12-20 ×1] `forge run profile|waste|...` 与普通 prompt 可能重名（如 “profile the database queries”）：仅当子命令后的参数是 UUID run id（compare 需两个）时才走分析子命令，否则照常作为 prompt 运行。来源：Execution Engine 2.0 自审
- [2026-12-20 ×1] 用户自定义 agent 使用短 id（如 `nsh-engineer`）会遮蔽同名 `builtin:nsh-engineer` 短别名；归档自定义 agent 后该短别名会指向已归档记录而不可用，模板成员应写完整 `builtin:...` 或删除/重命名冲突的自定义 agent。来源：Forge 2.0 smoke 测试
- [2026-12-20 ×1] `forge agent run/--conversation` 仅从会话末尾的 user turn（最后一条 agent 消息之后）重新发送图片；历史中的旧图片只作为文本上下文，避免每轮重复上传。来源：Forge 2.0 附件/成本优化
- [2026-12-20 ×1] Advanced Architecture 第一轮基础：`forge-artifacts::ObjectStore`（树/快照/差异/GC，`objects/b3` 与 artifacts 共用 CAS、DB 用 hex TEXT）、`forge-codegraph::EngineeringGraphService`、`ExecutionManifest`（`execution_manifests`，`forge run/team` 自动记录）、`observations`（确定性 detectors，`forge observations collect|list`）、`forge-evaluation::independent`（独立 evaluator + `benchmarks/fixtures/foundation/` 6 个 fixture + promotion gate）；CLI `forge fabric capture|diff|read|verify|gc`、`forge manifest`、`forge observations`、`forge evaluate ...`，工具新增 `engineering_context`。`forge run/team` 启动时抓取项目快照、结束时生成 `run.change_set` 事件；大仓库捕获是全量读取工作区文件，较慢。详见 `docs/FORGE_ADVANCED.md`。来源：Forge Advanced Architecture round 1
- [2026-12-20 ×1] Advanced round 2（Loop A）：迁移 `0018_virtual_workspace.sql` 新增 `workspace_layers`；`forge-workspace` 的 `VirtualWorkspace`（写入需 expected content id、revision CAS、`apply_transaction` 原子多文件、`checkpoint_snapshot`/`discard`）、`Materializer`/`MaterializationPool`（按 snapshot delta 同步到 slot，sidecar manifest 在 slot 外，保留 target 等未跟踪构建产物）；`forge-codegraph::GraphOverlay`（merged source 查询、public API fingerprint、invalidated consumers）与 `replace_symbol_body`（brace 语言 body 替换，工具接入 ToolGateway/runtime）；CLI `forge fabric layer ...`（含 `context`、`replace-symbol-body`、`materialize`）。Sanguo 真实实验全程只读：snapshot 440 文件（411 dirty + 25 untracked），虚拟层编辑+签名变更触发 `App.tsx` 失效消费者，checkpoint 441 文件，materialize 到 /tmp 后 Sanguo 源文件 hash 未变。完成路线见 `docs/ADVANCED_COMPLETION_PLAN.md`。来源：Forge Advanced Architecture round 2
- [2026-12-20 ×1] NSH `nsh test --target ios` 的测试 host（com.longbridge.nsh.host）使用 generic Info.plist，不带 nsh.json 的横屏方向，所以截图默认竖屏；布局必须同时兼容 402×874 竖屏与 874×402 横屏，`nsh test` 不要全量跑（会挂起），逐个 test 文件运行。来源：sanguo iOS 验证
- [2026-12-20 ×1] Advanced 完成轮：迁移 `0019`（evolution）与 `0020`（lab）；`forge evolution` 支持 Agent/Team/Knowledge/Skill（`<data_dir>/skills` overlay）以及 Workflow/Tool/Provider/ContextPolicy/RuntimeComponent 配置修订（`active_config`）全部提升/回滚；`forge actions plan|impact|run`（持久缓存 `action:<fingerprint>`）；`forge lab candidate|bundle|promote|rollback|harness`（macOS Seatbelt 沙箱：仅 macOS `sandbox-exec`、默认开启 `--no-sandbox` 可关、严格读/写/网络策略（构建只写 slot + slot 内 TMPDIR；harness 不可读 evaluator；`--allow-network`/`allow_network` 显式放网；bundle 要求沙箱构建且 binary BLAKE3 与构建记录一致）+ `forge doctor` preflight；Pi runtime dist 自动回退复制；真实沙箱自构建 `cargo build -p forge-cli --offline` 验证通过）；NSH 工作区支持建层/写文件；大量巨型 Rust 文件已拆分并把单测移到 `*_tests.rs`（`cargo check --all-targets` 0 warnings）。来源：Advanced completion v2
- [2026-12-21 ×1] 模型配置：Forge 自有 `<data_dir>/pi/models.json` + `auth.json` 是运行时唯一配置（`PI_CODING_AGENT_DIR`）；缺失时 `forge_runtime::ensure_agent_config` 自动从 `~/.pi/agent` 迁移（合并 auth，字面量 apiKey 移入 auth.json 并改成 `FORGE_PI_AUTH_<hex>` 环境变量引用）；设置 → 模型与供应商 可新增/编辑/删除 Provider、合并导入旧配置；`load_models` 只读 Forge 配置，注意不要回到只读 `~/.pi/agent`。来源：provider 配置迁移 + 自定义 Provider
- [2026-12-21 ×1] 对话渲染/工具条：助手 Markdown 用 NSH `nsh/base` `TextView`（`ui/markdown.tsx`，streaming + streamingCaret、classes/styles 映射 Forge token、codeBlockActions copy；TeamTaskCard 复用）；工具调用默认收起为 `ToolStrip`（收起时只显示当前正在执行的工具或完成汇总，不再平铺所有 chips；点开才显示全部 ToolRow 详情；失败红色警示 + 计数不自动展开；失败历史调用在详情行内重试：`/tool/retry {runId, callId}` 用存储参数经 ToolGateway 重跑并更新 tool_calls + `tool.retry` 事件，ask 策略不绕过审批）；原型 `design/prototype-markdown-tools.html`。来源：Markdown 渲染 + 工具输出收起 + 重试
- [2026-12-21 ×1] 任务/对话：迁移 `0021_run_threads` 给 `runs` 增加 `thread_id`（从 transcript 回填）；同一 thread 的续聊/重试在 UI 合并成一个任务（首条请求为标题、最新 run 状态、N 轮），打开任务会加载线程内全部 runs 作为 turns；`/task/delete {taskId}` 拒绝执行中任务，清理该线程所有 run 关联表 + `sessions/session-<thread>` + `attachments/<run>`；工具调用按 turn 合并为 `ToolTrace` 分组（error/diff/output 按需展开），原型 `design/prototype-tools.html`。来源：失败会话续聊 + 删除任务 + 工具排版

- [2026-12-21 ×1] Context Mode（原生，非第三方插件）：迁移 `0022_context_mode` 建 `context_sources`/`context_chunks`；`forge-tools/src/tools_context.rs` 实现 `ctx_execute/batch/index/search/stats/purge`（project root 为 scope，约 4KB 分块，`instr(lower(...))` 搜索，保留 start_line；ctx_batch 每命令独立 source，命令文本不作为内容索引；ctx_purge 走 WritePolicy 审批且按 label 只删最新一条）；`ToolGateway::with_context_mode(true)` 才暴露 ctx_*，拒绝 >16KB 整文件 read_file、自动索引 >16KB run_command 输出（索引后 metadata 不再重复 stdout/stderr，预览缩到 2KB/流）；受限 agent 只追加 ctx_index/search/stats（exec 工具需 `run_command`），scoped team 任务禁用 ctx_execute/batch/purge；Pi runtime `runtime/pi/src/context-tools.ts` 加同名 schema；桌面 TopBar 开关持久化 `contextMode`，`/run` 和 `/team/start` 可传 `contextMode`；CLI `forge run/team --context-mode`。详见 `docs/CONTEXT_MODE.md`。来源：Context Mode 实现 + 独立 review 修复 + 真实模型 smoke

## 用户对本项目的偏好

