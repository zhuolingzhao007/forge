# Forge desktop motion

Motion explains navigation, interaction and live work. The desktop uses the existing
theme and UI components; execution, persistence and request timing stay in their
current owners. Shared timing and native motion specifications live in
`src/ui/motion.ts`.

## Component boundary

Business components use Forge's `src/ui/` controls. `ui/shadcn.tsx` supplies
shadcn action surfaces, navigation and structural primitives; `ui/primitives.tsx`
adds Forge's semantic button variants and selectors. Shared inputs live in
`ui/input.tsx`, overlays in `ui/overlays.tsx`, entry and glyph motion in
`ui/MotionView.tsx`, and expandable content in `ui/Disclosure.tsx`.

Use `nsh-shadcn` for controls whose public API meets the need. The UI layer keeps
explicit native adapters for editing with selection, paste and IME controls,
overlay focus and animation hooks, and retained height reveals, which shadcn's
current API does not expose. Native `Editor`, `DiffView` and text rendering remain
specialized surfaces. `View`, `Text`, `Scroll` and reactive primitives are layout
and state foundations and need no forwarding wrappers. Unstyled structural
shadcn parts can be re-exported; behavior and visual policy have one owner.

## Motion inventory

| Change | Motion | Owner | Behavior to preserve |
|---|---|---|---|
| Main or settings page changes | New content fades in and rises 4pt, 180ms | `PageOutlet` | One mounted page; old loads and local state dispose normally |
| Navigation or list selection | Background and color, 120ms | Styled controls and Sidebar | Existing keyboard, selection and focus semantics |
| Button press | Scale to 0.98, short return | Styled buttons | Disabled controls remain inactive; commands run immediately |
| Input focus, switch, checkbox | Border, thumb or check transition | Styled controls | No text or input geometry shift |
| Popover opens/closes | Fade and scale from 0.98; exit faster | Native Popover | Native focus, dismissal and noninteractive exit |
| Dialog opens/closes | Native fade | Native Dialog | Native modal lifecycle; no second custom fade |
| Right work panel opens/closes | Local layout transition; content enters from 8pt right | `RightPanelHost` | No global animation of streaming text |
| New user turn or content block | One short fade/rise | Chat view and `FlowBlocks` | History, reopened runs and live-to-history conversion do not replay |
| Thinking or tool details expand | Native height reveal and arrow rotation | `FlowBlocks`, `ToolLine` | Incremental text grows directly; selection and copying still work |
| Tool or send/stop state changes | Fixed-size glyph transition | `ToolLine`, Composer | Backend state changes immediately |
| Pending approval, plan or question | Fade and rise from 8pt | `PendingInteractionDock` | Expired or failed actions never look successful |
| Streaming response | Existing native Markdown and caret | `MarkdownText` | No second typewriter, paragraph remount or token-by-token scroll animation |
| Failure, completion or cancellation | Short status transition; stop activity | Chat and timeline | Retain partial/unsaved output; do not animate away an error |

Durations start at 140ms for feedback, 240ms for content, 300ms for panels
and 160ms for exits. Navigation uses a 12pt rise over 280ms; selected details
move 10pt over 220ms; cards rise 10pt at 0.98 scale over 240ms. A list's
first six entries may start 25ms apart, capped at 150ms, rather than queuing
the whole result set. Prefer opacity and transform. Animate layout only
around explicit local expansion, never around every stream update or window resize.
Motion objects belong to component lifetimes and stop during cleanup. Entry
eligibility belongs to the current view and stable content keys, not to persistence.

System reduced motion lands immediately at the final state, including repeated
spinners, dots and carets. Status remains understandable through text and icons.
User scrolling keeps its reading position; motion never enables follow mode.

## Screen coverage

`EntryView` owns one-time appearance. `SwitchView` replays a local transition
only when a selection or execution phase changes, without remounting its inputs
or scroll containers. `SelectionTabs` uses the native spring indicator;
`Disclosure` owns retained height reveals. Every business screen composes these
controls instead of creating its own animation objects.

| Surface | Triggers and visible changes | Keep stable |
|---|---|---|
| Sidebar | Active navigation rail grows and shifts; recent task status changes locally | Task identities, search text, route handling |
| Settings | Vertical category indicator moves; saving/error/saved feedback changes in place | Search, modal focus and form drafts |
| Right panel | Horizontal tab indicator moves; selected task/approval details slide in place | Existing scroll containers and panel width |
| Project tree | Explicit directory expand/collapse animates local layout and the folder icon | Filter/refresh results and flat tree connectors |
| Project card/selector | Project details reveal, stage/recovery feedback, selection glyph, popup arrow | Project selection and preview validation |
| Onboarding | Steps change spatially; step dots grow; capability cards enter in a bounded stagger | Back/next state, dismissal and keyboard |
| Runs/cost | Stable task and ranking cards enter with short stagger; selected details change | Delete controls and existing filtering |
| Git | Changes/branches/history, selected diff/commit details, AI review and restore confirmation | Diff/editor state and unsubmitted commit text |
| Verification | Level explanation, execution/result state, check glyphs, failed-command log reveal | Commands, cancellation and complete log text |
| Code map | Map node selection and module/file/symbol inspector detail transitions (map positions stay static, no layout animation on refresh or selection) | Search text, map scope/breadcrumb, selected node, source editor and request ordering |
| Fabric | Layer selection, snapshot and pointer results | Existing materialization actions |
| Knowledge/skills | Scope/selection, memory cards, import preview and save/error feedback | Editors, identifiers and search drafts |
| Evolution/lab | Level/selection, proposal details, bootstrap stages, patch/build logs, replay/experiment results | Output text, forms and evidence |
| Composer | Attachments and queued follow-ups reveal; new tiles enter; command/mention panels enter | Ref, IME, selection, immediate sends and stops |
| Chat | Waiting/thinking/tool/answer/confirmation/terminal phase feedback; plan/result cards reveal | History baselines and per-token rendering |
| Approval | Selection/submitting/error states change locally; failed actions retain drafts | Stale-response guards and real completion |
| Team/workers | Member detail reveal, worker phase/statistics, diagnostics tabs, appended segments and final outcomes | Historical first snapshots and manual reading position |
| Shared feedback | Notice strips reveal; file changes, per-file diff and rollback history expand; verification status glyphs change | Existing lazy reads, hunk actions and text selection |

Do not animate every token, timer tick, filesystem refresh or full historical
replay. Entries in an ordinary results list may play once on mount; chat/team
history must first establish its existing-content baseline. Detailed playback
regressions use native transformed hit geometry: `viewStyle()` reports target
styles and cannot prove that an intermediate frame was displayed.

## Verification

Run `scripts/agent-test.sh run ui` from the repository root. Check fast repeated
navigation, panel toggling, history reopen, appended blocks, streaming, errors and
reduced motion. Use the same mocked chat input before and after when comparing
native work; trace timings are observations, not a promised frame-rate budget.

On macOS, inspect the entry and end states, interrupted transitions, keyboard
focus, text selection and long-output scrolling. Review light and dark colors,
radii, type, spacing, alignment, hover, pressed, disabled, loading and error states.
Headless tests cover behavior and native operations; screenshots and host checks
establish visual quality. Record any host checks that could not be performed.

Verified on macOS on 2026-12-30: rapid page switching, native selection replacement,
timeline expansion, settings open/close, returning to the composer after navigation,
and light/dark screenshots. Headless coverage includes reduced motion, history
baselines, cancellation, panel resizing and inherited hover colors.
The expanded coverage passed `RUST_TEST_THREADS=1 scripts/agent-test.sh --force run ui`:
383 passed, 0 failed, 9 skipped. Three playback tests verify start, intermediate
and final native hit geometry, including reduced motion; they do not infer motion
from target styles. An isolated macOS smoke run also passed shared state switching
with retained input and production PageOutlet navigation (2/2). Host screenshots
wait for stable frames and therefore do not establish intermediate visual timing.
Every workflow in the coverage table has not been exercised end to end on a host.
The existing native session-lease test failed under parallel execution
and passed alone and serially; its cause is unresolved. Windows/Linux host behavior,
long-running frame rate and real OS reduced-motion changes remain unmeasured.

The same seven mocked chat scenarios passed before and after. Their headless trace
reported 22,839 → 23,717 native operations (+3.8%) and 584 → 588 peak nodes.
Commit-time median was 66 → 125µs and p95 was 1,368 → 3,443µs; these are single-run
observations including input/control migration, not an isolated animation benchmark
or a measurement of host frame rate.

After the broader screen coverage, the same seven chat scenarios still passed.
Compared with the first motion implementation, native operations were
23,717 → 27,327 (+15.2%) and peak nodes 588 → 619. Commit-time median was
125 → 72µs and p95 3,443 → 1,930µs. Timing variation does not establish a speedup;
these single-run traces quantify additional UI work, not sustained host smoothness.
