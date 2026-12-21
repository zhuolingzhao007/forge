# Forge Desktop UI Spec (v1)

## Product position
A local AI software engineering workbench: one window to pick a project, describe a task, watch a capable agent work, approve risky actions, inspect the diff and verification evidence, and revisit run history. No terminal required for the main loop.

## Layout (1280x800 baseline)
- **Top bar (48px)**: Forge mark · Project selector (folder picker) · Model selector (provider / model, default "Auto") · Context Mode toggle · Runtime status dot · Settings.
- **Left sidebar (248px)**: primary nav (对话 / 任务 / 团队 / 验证 / 知识) + recent tasks with status dot, relative time, round count and delete action.
- **Center workbench**:
  - Thread header: task title, run status pill, strategy chip.
  - Scrollable conversation (max content width 820px): user message, agent message stream, collapsible tool-call rows, diff summary card, verification card, approval card, error block.
  - Composer pinned to bottom: attachment strip (when files/images are pending), auto-growing multiline input (min 44px, max 160px, internal scroll beyond), attach buttons (file / image / clipboard image), send button, hint "Enter 发送 · Shift+Enter 换行", model/strategy context.
- **Right inspector (320px, collapsible)**: current run summary, steps/todos, changed files, verification results, metrics (wall time, spans, tokens/cost, tool calls).
- **Settings dialog (760px, four tabs)**: 通用 (theme, approval policy), 模型与供应商 (provider select, credential/base URL status, default model, refresh models), 团队默认 (max parallel agents, default verification level), 数据与关于 (data dir / project root / Pi config paths with "在访达中打开", app version, shortcuts).
- **Design prototypes** (`design/`): `prototype.html` (baseline workbench), `prototype-settings.html` (four-tab settings dialog), `prototype-attachments.html` (composer attachment strip, pickers and sent-message chips), `prototype-tools.html` (grouped tool-call timeline and one-task-per-conversation sidebar), `prototype-markdown-tools.html` (NSH TextView Markdown rendering + default-collapsed live tool strip + retry).

## Visual system
- 8px spacing grid, radius 8/12px, 1px hairline borders, subtle elevation only for popovers/modals.
- Semantic tokens: bg, surface, surface-raised, border, text, text-muted, accent, accent-fg, success, warning, danger.
- Typography: 13px body, 12px meta, 15px section titles, 20px brand; monospaced only for code/diff.
- States: hover wash, pressed scale 0.98, focus ring, disabled 40%, skeletons for loading, empty state with one primary action.
- Motion: 120–180ms ease-out fades/slides for popovers, cards, streaming caret; honor reduced motion.

## Interaction rules
1. Open project → pick folder → project persisted, recent runs filtered.
2. Type task → Enter (without Shift) sends; Shift+Enter newline; while running Send becomes Stop.
3. Streaming text renders incrementally in the scrollable thread; auto-scroll unless user scrolled up.
4. Assistant replies render Markdown through NSH `TextView` (streaming + caret while running, code block language label + Copy action, lists/tables/alerts). Tool calls default to one collapsed activity strip per turn: while closed it shows only the current running tool (`正在执行 <tool> · <arg>` + progress) or the finished summary (`已执行 N 个工具 · X 失败 · 耗时`); click opens the full trace rows with expandable error / diff / output. Failures show a red alert icon + failure count but never auto-expand, and failed tools offer a retry action in the expanded row detail.
5. Write operations ask for approval when policy is Ask; approval card shows path + summary + diff preview.
6. Result states always show evidence: changed files, verification outcome, and what was NOT verified.
7. Errors show cause + next action (Retry / Open settings / View log); never raw JSON by default; raw events/metrics live under "诊断" disclosure.
8. Model selector lists configured providers/models from Pi config; choosing one is remembered for the next run.
9. Top-bar **Context Mode** toggle persists `contextMode` in `ui-settings.json` (default off), sends it with `/run`, and shows a `Context Mode` chip in the composer while active. When on, chat and team workers expose the native `ctx_*` tools, reject large full-file reads, and index large outputs locally (see `docs/CONTEXT_MODE.md`).

## Status in the current NSH build
- Model selector popover (searchable, grouped by provider) with selection persisted across restarts in `$FORGE_DATA_DIR/ui-settings.json`; Settings dialog edits default model, theme, approval policy (`allow` / `ask` / `readonly`), and team defaults (max parallel agents, final verification level), all persisted in the same file.
- Settings dialog is split into four tabs (通用 / 模型与供应商 / 团队默认 / 数据与关于); it shows provider credential status (read-only; Pi owns `~/.pi/agent/auth.json`), model count/base URL, data & project paths with Finder reveal, app version and shortcuts.
- Auto-growing multiline composer (max 160px); Enter sends, Shift+Enter inserts a newline; Send becomes Stop while running.
- **Chat attachments**: 添加文件 (`Picker.pickFiles`), 添加图片 (`Picker.pickImages`, max 1600px JPEG/PNG) and 粘贴图片 (`Clipboard.readImage`). Up to 5 attachments per message, 4 MB each, 8 MB total. Pending items show a thumbnail (images) or file tile with remove; sent messages show compact attachment chips, and history keeps name/type/size. On send, Rust stages copies under `$FORGE_DATA_DIR/attachments/<runId>/`, inlines UTF-8 text/code files as a `<file>` block (up to 128 KB; longer text is truncated to 128 KB with the full copy saved), and passes images to the Pi runtime as base64 image content (`session.prompt.images`). Binary files (PDF, archives, …) are saved and noted by path only; their bytes are not extracted or inlined.
- Conversation continuations reuse the persisted Pi session (`threadId`), so follow-up messages keep prior context. Runs store `thread_id` (migration 0021) and the sidebar / 任务 page group runs by thread into one task (first request as title, latest run status, "N 轮" badge); opening a task loads every run in the thread as turns.
- Task deletion: each task row (sidebar and 任务 page) has a trash action with a confirmation dialog. `POST /task/delete {taskId}` blocks live tasks and otherwise removes all runs of the thread, their owned rows (`tasks`/`attempts`/`tool_calls`/`events`/`verification_results`/`observations`/spans/…), and the Pi session/attachment directories; deleting the selected task resets the chat view.
- Approval policy `ask` blocks write/run tools and shows an inline approval card; `readonly` denies them.
- Tool calls use `ToolStrip` + `ToolRow`: default collapsed per turn; closed state shows only the current running tool `正在执行 <tool> · <arg>` + progress, or `已执行 N 个工具 · X 失败 · 耗时` when done (no flat list of every tool). Expanded trace lists all historical tool rows that expand to error/diff/output; edit/write diffs render inline (per-turn 修改摘要 card remains). Failed historical calls expose `重试` in the row detail via `POST /tool/retry {runId, callId}` (re-runs stored args through ToolGateway with current WritePolicy, updates the tool_calls row + `tool.retry` event; `ask` policy returns a clear message instead of bypassing approval).
- Assistant Markdown is rendered by `ui/markdown.tsx` wrapping `TextView` from `nsh/base`; `TeamTaskCard` uses the same renderer for worker output. Verification results show inline and in the 验证 page.
- Verification page runs L1–L5 verification and records results; 知识 page lists/adds project knowledge and experiences; 运行 page lists history; 团队 page shows submitted plans; 诊断 disclosure hides raw events/spans.
- The Pi runtime process is shared across runs and the SQLite store is cached per data dir for faster follow-up runs.

## Multi-agent Team mode (macOS desktop)
- Target: macOS native host only (`nsh run .`); there is no web build for the desktop UI (the native bridge links tokio/SQLite and does not compile to wasm).
- **Team page** (团队), composed from `src/components/team/`: `TeamView` (shell/header), `TeamSetup` (goal + execution settings), `TeamPlanPreview` (plan card + JSON edit), `TeamRunView` (run summary, verification, changed files), `TeamTaskCard` (task status/tools/output) and `TeamApprovalCard` (inline approvals). Status formatting lives in `src/ui/format.ts`.
  - Enter a goal → the planner agent (read-only tools + `submit_plan`) produces a task plan with dependencies, write scopes and acceptance criteria.
  - Review the plan, edit it as JSON, choose max parallel agents (1–8, options 1/2/3/4/6/8, default from Settings) and optional final verification (L1–L5, default from Settings), then start. Planner tasks may include `kind`, `resources`, `skills` and `isolation` (`shared` default, or `worktree`); workers receive skill context by task skill ids and upstream dependency summaries (`dependency-results`).
  - Final verification reuses the verification cache with a workspace-content fingerprint that includes untracked file contents and non-git tree hashes; no longer disabled for team runs.
  - Workspace isolation: tasks with `isolation: "worktree"` run in a detached git worktree under `$FORGE_DATA_DIR/worktrees/...` seeded with the main workspace's uncommitted state (frozen into a temporary base commit), so independent build-heavy tasks can compile in parallel without sharing build directories; successful task changes are copied back to the shared workspace and the worktree is removed. LayerFS vs worktree evaluation is recorded in `docs/decisions/0002-layerfs-vs-worktree.md`.
  - Live run view shows each task's status, duration, tokens, tools, streaming text, dependencies, write scope and inline approval cards (when policy is `ask`).
  - Cancel stops running workers and marks unfinished tasks cancelled/blocked; historical team runs reopen in the same view.
- **Chat plan card**: any plan submitted through `submit_plan` renders an execution-plan card with a 以团队执行 action that loads the plan into the Team page.
- **Backend routes** (`ext/ui-native/src/team.rs` + `lib.rs`): `/team/plan`, `/team/start`, `/live` (`{runs, teams}`), `/cancel`, `/approve`, `/events` (`team` payload reconstructed from `team.plan` / `team.task` / `team.result` events and the `tasks` table).
- Workers run on the shared Pi runtime through `SessionToolRouter`, each with its own session, write scope, run-scoped task id, tool gateway and approval target; the DAG scheduler enforces dependencies, max concurrency, resource caps and non-overlapping write leases.

## UI code structure (apps/desktop/ui/src)
- `store.ts`: composition root only; builds the shared reactive core, injects slice dependencies, wires cross-cutting polling/approval/knowledge/verify actions, and exports `AppState = ReturnType<typeof createAppState>`.
- `state/`: reactive slices — `core.ts` (signals, notice, derived selectors, run-detail reset helpers), `attachments.ts` (file/image/clipboard intake), `chat.ts` (single-run lifecycle), `team.ts` (team plan/run lifecycle), `settings.ts` (bootstrap, persistence, project switching).
- `lib/`: pure framework-free helpers — `models.ts` (model value parsing/labels), `options.ts` (shared select options), `teamPlan.ts` (plan normalization), `turns.ts` (run detail → chat turn mapping), `attachments.ts` (attachment DTO mapping).
- `ui/`: styled primitives and shared presentation — `primitives.tsx` (Btn/Chip/Field/FormSelect/ChoiceCard/inputClass), `page.tsx` (PageView/PageHeader/NoticeBar/PageContent/PageScroll), `cards.tsx` (Diff/Verification cards), `attachments.tsx`, `format.ts` (status/duration/label formatting).
- `components/`: page-level shells (`TopBar`, `Sidebar`, `RunsView`, `VerifyView`, `KnowledgeView`, `SettingsDialog.tsx`) plus feature groups: `chat/` (panel, turn, composer, tool row, plan card), `team/` (view, setup, plan preview, run view, task card, approval), `settings/` (parts, draft, General/Models/Team/Data tabs), `inspector/` (panel + pure presenter).
