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

Durations start at 120ms for feedback, 180ms for content, 240ms for spatial
changes and 120ms for exits. Prefer opacity and transform. Animate layout only
around explicit local expansion, never around every stream update or window resize.
Motion objects belong to component lifetimes and stop during cleanup. Entry
eligibility belongs to the current view and stable content keys, not to persistence.

System reduced motion lands immediately at the final state, including repeated
spinners, dots and carets. Status remains understandable through text and icons.
User scrolling keeps its reading position; motion never enables follow mode.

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
`RUST_TEST_THREADS=1 scripts/agent-test.sh --force run ui` passed 370 tests with
9 skipped. The existing native session-lease test failed under parallel execution
and passed alone and serially; its cause is unresolved. Windows/Linux host behavior,
long-running frame rate and real OS reduced-motion changes remain unmeasured.

The same seven mocked chat scenarios passed before and after. Their headless trace
reported 22,839 → 23,717 native operations (+3.8%) and 584 → 588 peak nodes.
Commit-time median was 66 → 125µs and p95 was 1,368 → 3,443µs; these are single-run
observations including input/control migration, not an isolated animation benchmark
or a measurement of host frame rate.
