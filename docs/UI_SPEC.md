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

## Gaps in the current NSH build (to close against this spec)
- No provider/model settings or selector; model fixed to first available.
- No message scrolling/overflow containment; input is single-line, not auto-growing.
- No approval cards, diff viewer, stop button, verification summary view, or settings modal.
- Raw events/metrics shown as primary content instead of inspector disclosure.
