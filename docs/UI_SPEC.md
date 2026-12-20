# Forge Desktop UI Spec (v1)

## Product position
A local AI software engineering workbench: one window to pick a project, describe a task, watch a capable agent work, approve risky actions, inspect the diff and verification evidence, and revisit run history. No terminal required for the main loop.

## Layout (1280x800 baseline)
- **Top bar (48px)**: Forge mark · Project selector (folder picker) · Model selector (provider / model, default "Auto") · Runtime status dot · Settings.
- **Left sidebar (248px)**: primary nav (对话 / 运行 / 团队 / 验证 / 知识) + recent runs with status dot and relative time.
- **Center workbench**:
  - Thread header: task title, run status pill, strategy chip.
  - Scrollable conversation (max content width 820px): user message, agent message stream, collapsible tool-call rows, diff summary card, verification card, approval card, error block.
  - Composer pinned to bottom: auto-growing multiline input (min 44px, max 160px, internal scroll beyond), send button, hint "Enter 发送 · Shift+Enter 换行", model/strategy context.
- **Right inspector (320px, collapsible)**: current run summary, steps/todos, changed files, verification results, metrics (wall time, spans, tokens/cost, tool calls).
- **Settings dialog**: provider/model management, default model, runtime status, data directory.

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
4. Tool calls render as compact one-line rows, expandable to args/output.
5. Write operations ask for approval when policy is Ask; approval card shows path + summary + diff preview.
6. Result states always show evidence: changed files, verification outcome, and what was NOT verified.
7. Errors show cause + next action (Retry / Open settings / View log); never raw JSON by default; raw events/metrics live under "诊断" disclosure.
8. Model selector lists configured providers/models from Pi config; choosing one is remembered for the next run.

## Status in the current NSH build
- Model selector popover (searchable, grouped by provider) with selection persisted across restarts in `$FORGE_DATA_DIR/ui-settings.json`; Settings dialog edits default model, approval policy (`allow` / `ask` / `readonly`), and shows provider credentials status.
- Auto-growing multiline composer (max 160px); Enter sends, Shift+Enter inserts a newline; Send becomes Stop while running.
- Conversation continuations reuse the persisted Pi session (`threadId`), so follow-up messages keep prior context.
- Approval policy `ask` blocks write/run tools and shows an inline approval card; `readonly` denies them.
- Tool rows expand to output; write/edit diffs show in a 修改摘要 card; verification results show inline and in the 验证 page.
- Verification page runs L1–L5 verification and records results; 知识 page lists/adds project knowledge and experiences; 运行 page lists history; 团队 page shows submitted plans; 诊断 disclosure hides raw events/spans.
- The Pi runtime process is shared across runs and the SQLite store is cached per data dir for faster follow-up runs.

## Multi-agent Team mode (macOS desktop)
- Target: macOS native host only (`nsh run .`); there is no web build for the desktop UI (the native bridge links tokio/SQLite and does not compile to wasm).
- **Team page** (团队):
  - Enter a goal → the planner agent (read-only tools + `submit_plan`) produces a task plan with dependencies, write scopes and acceptance criteria.
  - Review the plan, edit it as JSON, choose max parallel agents (1–4) and optional final verification (L1–L5), then start.
  - Live run view shows each task's status, duration, tokens, tools, streaming text, dependencies, write scope and inline approval cards (when policy is `ask`).
  - Cancel stops running workers and marks unfinished tasks cancelled/blocked; historical team runs reopen in the same view.
- **Chat plan card**: any plan submitted through `submit_plan` renders an execution-plan card with a 以团队执行 action that loads the plan into the Team page.
- **Backend routes** (`ext/ui-native/src/team.rs` + `lib.rs`): `/team/plan`, `/team/start`, `/live` (`{runs, teams}`), `/cancel`, `/approve`, `/events` (`team` payload reconstructed from `team.plan` / `team.task` / `team.result` events and the `tasks` table).
- Workers run on the shared Pi runtime through `SessionToolRouter`, each with its own session, write scope, run-scoped task id, tool gateway and approval target; the DAG scheduler enforces dependencies, max concurrency, resource caps and non-overlapping write leases.
