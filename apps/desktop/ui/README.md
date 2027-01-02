# Forge desktop UI (macOS)

Run the affected builds, type checks and tests locally before opening a PR. From the repository root, `python3 scripts/delivery.py verify` selects the checks using the CI path rules and records the source snapshot and logs. CI verifies the PR again (`apps/desktop/ui/**` changes run `Desktop UI`, shared protocol or unknown paths run additional jobs, and pure docs skip tests). Merges to `master`, manual runs and a weekly cron run the full matrix. See [CONTRIBUTING.md](../../../CONTRIBUTING.md#pr-按受影响范围跑测试--全量兜底). For local setup or app launch, build the Pi runtime from the repository root using the [setup instructions](../../../README.md#build--test), then run the required command in `apps/desktop/ui`.

Development and CI use NSH 0.12.0 with the matching native runtime in [ext/ui-native/Cargo.toml](ext/ui-native/Cargo.toml). Update the project manifests and lockfiles together with the CLI and CI version when upgrading.

```sh
nsh check
nsh test
nsh run .
```

`App.tsx` registers pages. `src/store.ts` composes feature state from `src/state/`. `src/api.ts` sends JSON through `ForgeApi.request` to the Rust bridge in `ext/ui-native/src/lib.rs`. The bridge is a path dependency in `nsh.json`. NSH generates declarations in `.nsh/types` and builds the native module separately from the root Cargo workspace.

`state/conversation.ts` owns conversation signals. `createCore(view)` receives accessors without setters and read-only timeline/queue arrays; chat, live polling, review and verification receive their required mutation commands at composition time. Keep lane selection orchestration inside chat so switching lanes preserves the old thread's queue and rejects late history. `tests/support/stateContracts.ts` checks the public boundary during `nsh check`. The [architecture checklist](../../../ARCHITECTURE.md) records remaining boundaries to tighten.

The native entry registers the API and controls; `routes.rs` dispatches requests, `host_runtime.rs` owns host/runtime lifetimes and resource discovery, and `icons.rs` renders native icons. Git branch, history and remote operations live in private `git/` modules and reuse the existing validated command helpers. Code proposal drafting, evaluation and replay live in `evolution_code/` and share one build lock and baseline builder. Preserve these owners when adding a route.
Native modules import services, state and protocol types directly from their owner. The architecture gate rejects top-level wildcard imports other than the NSH framework prelude; root-level test imports do not provide dependencies for production modules.
UI dependencies are acyclic and one-way: `components/` and `App.tsx` call store actions rather than importing runtime values from `state/`, pure formatters and label helpers live in `src/lib/` (so `lib/` and `state/` do not import `ui/format`), and shared code-map geometry types live in `src/lib/codeMapTypes.ts`.

Run `scripts/agent-test.sh run arch` from the repository root before a change and after adjusting module boundaries. It checks layering and reports files over the 500-line review threshold; 800 lines remains the hard limit for new non-test source files, including the native bridge and Pi. `python3 scripts/check-arch.py --size-report` lists the files to review.

Run one NSH command at a time. The development host reloads TSX and rebuilds Rust in place. `scripts/restart-ui.sh` from the repository root triggers a rebuild on the existing host or launches one. Use `--force` only to recover a stuck host.

Business views use the controls in `src/ui/`, based on `nsh-shadcn`. Shared inputs, overlays, disclosures and motion own their styling, lifecycle and reduced-motion behavior there. Native adapters preserve capabilities absent from the current shadcn API, including editor selection/IME/paste, searchable selects and retained height reveals. See [component boundaries and motion acceptance](DESIGN.md) before extending a control.

## Project initialization

For a manual smoke test, start a fresh host with `FORGE_DATA_DIR="$(mktemp -d)" nsh run .` and choose a disposable project directory. The temporary data directory isolates history, model settings and the built-in index. Confirmed file edits and an external index go into the selected project. [Migration 0036](../../../migrations/0036_project_workspaces.sql) adds directory identity and publication tracking to existing databases.

1. Open an empty folder. In a new chat, choose **描述要创建的项目** and check the draft. Add a source file in your editor and watch the card update. Rename the folder, select its old entry and use **重新定位** to find it. For a replacement repository, **作为新项目打开** asks for confirmation and creates a separate identity.
2. Click the project name below the composer, then **项目初始化 → 项目结构**. Select a module and inspect **开发环境** for command sources, working directories and available programs; click **运行验证** there for inline results, or use **重新检查** on a chat turn's verification card.
3. Under **项目初始化 → 代码图索引**, check the active provider, revision and skipped count. Pause and resume indexing. The built-in graph skips symlinks, binary files and source files over 512 KiB. Open **代码地图** in the sidebar to browse layered module dependencies, drill into modules (`展开` / breadcrumb `项目全景`), inspect module summaries, upstream/downstream links, verification commands and entry files. Use the unified search box to find modules/files locally or symbols via `/graph/search` with 200 ms debounce; selecting a symbol (or a file's symbol row) opens `SymbolDetail` with exact `selection` and current `graph_revision`. Click **查看文件** or reference rows to open the in-app review at that line; **AI 解读职责** only calls the model on explicit click and caches summaries by `graph_revision`.
4. **项目结构 → AI 解读** sends selected project material to the configured model on click. Edit the draft, then choose **存入项目知识** to reuse it in chat and Missions. For `AGENTS.md` or `.agent/project.toml`, preview the diff and confirm the write. Editing the draft or changing the file requires another preview.

## Conversation and delegated execution

`threadId` identifies the top-level conversation. `/run` accepts optional `executionMode` (`auto`, `single`, `team`), `pipeline`, `confirmMode`, and `planSource` (`runId`, `revision`). Omitted execution mode defaults to `auto`. The native bridge checks project ownership and the selected agent capability before starting a leased turn.

An approved, schedulable plan can pass through `PlanApprovalGate::after_approval` to `MissionService::delegate`. Mission state and the `run_missions` ownership record commit in one SQLite transaction, fenced by the parent run lease. A plan revision can be delegated once. The existing Mission runner owns scheduling, worker isolation, verification and recovery. The primary Pi session receives the terminal outcome and produces the answer in the same thread.

```mermaid
flowchart LR
    Composer --> ChatState[chat state]
    ChatState --> Run[/run]
    Run --> Turn[leased conversation turn]
    Turn --> Primary[primary Pi session]
    Primary --> Plan[approved plan]
    Plan --> Mission[Mission service and runner]
    Mission --> Result[terminal outcome]
    Result --> Primary
    Primary --> Timeline[conversation timeline]
    Mission --> Timeline
```

Live runs and persisted details expose `missionId`. Mission summaries expose their parent `runId` and `threadId` for history merging. Client state verifies those identities before selecting a collaboration or applying late responses. An unfinished collaboration keeps the thread busy after host recovery, so queued replies wait for it to settle. Standalone Missions created by earlier versions use the same recent-task list and retain their existing controls.

## Route contracts

Register each request and response in [src/api.ts](src/api.ts) or its [domain modules](src/api). The client and [ForgeMock](tests/support/forgeMock.ts) derive route names, arguments and results from `Routes`. Use `Route` for required payloads and `Query` for optional ones. Keep flexible data confined to the specific JSON field that needs it. The native handler validates incoming values, including requests from older clients.

Rust defines shared [desktop types](../../../crates/forge-protocol/src/desktop.rs) and [project requests and responses](../../../crates/forge-protocol/src/project.rs). After changing a shared type, run the following from the repository root and commit [generated.ts](src/api/generated.ts) with the source change.

```sh
FORGE_UPDATE_BINDINGS=1 cargo test -p forge-protocol desktop_bindings
```

The regular Rust test compares the checked-in declarations against the Rust types. `nsh check` checks route usage and the invalid calls in [apiContracts.ts](tests/support/apiContracts.ts).

## Internationalization

UI copy uses semantic dotted message keys via `t(key, params)` from `src/i18n/`. `t` accepts only `MessageKey` (`keyof typeof zh`), so `nsh check` rejects unknown keys and provides autocomplete. Do not write raw Chinese strings into JSX text, label/title/placeholder props or notices; call `t` inside JSX expressions, props, getters, helper functions or event handlers — never at module top level.

- **Dictionaries:** add keys to both `src/i18n/locales/zh/<ns>.ts` and `src/i18n/locales/en/<ns>.ts` under an existing namespace (see `src/i18n/locales/zh.ts`; add a namespace to both `zh.ts` and `en.ts` only when needed). English modules are typed `Record<keyof typeof <ns>Zh, string>` and `en` as `Record<keyof typeof zh, string>`, so missing, extra or duplicate keys fail `nsh check`. `tests/unit/i18n.test.ts` also checks `{placeholder}` parity.
- **Parameters and plurals:** use `{name}` placeholders (`count` and `n` act as aliases). Count strings use `_one`/`_other` entries in both `zh` and `en` files (both hold the same Chinese text in `zh`); `t(key, { count })` selects by CLDR category.
- **Option maps and controls:** option/label constants store `MessageKey` values (`msgKey("...")`, `Record<string, MessageKey>`) and render through `{t(item.label)}`. Controls in `src/ui/primitives.tsx` (`FormSelect`, `ChoiceGroup`, `SegmentedChoice`) take already-localized strings, so pass mapped labels with `t(...)` at the call site.
- **Persistence:** the native bridge stores `language` (`"zh"` or `"en"`, default `"zh"`) in `ui-settings.json`; `src/state/settings.ts` calls `setLocale` on bootstrap, save and rollback. Never wrap logic comparisons, API payloads, LLM prompts, `testID`s or backend trace text in `t()`; compare stable codes/ids, not translated labels.
- **Tests:** `tests/ui/i18n.test.tsx` switches language from settings and sweeps all main pages and settings tabs in English, failing on leftover Chinese chrome (language names excluded) or leaked keys. See [CONTRIBUTING.md](../../../CONTRIBUTING.md#界面文案与国际化).

## Incremental updates

- [Task sync](src/state/polling.ts) waits on `/sync/wait` for active runs, a Mission or a watched project. The [native bridge](ext/ui-native/src/ui_sync.rs) returns a process epoch and counters for runs, Mission state, traces and projects. The desktop batches bursts over 100 ms and reconciles active tasks about every two seconds.
- [Project state](src/state/project.ts) calls `/project/prepare` when a workspace opens and `/project/status` on updates, even while chat is idle. A new host epoch restarts preparation. Responses must match the current selection, project ID and root. The [project bridge](ext/ui-native/src/project.rs) also handles relocation, AI analysis and rule previews. The apply request carries the preview hash.
- On a failed wait, the client reads current data and retries with a delay of 250 ms to two seconds. A new epoch invalidates cached run revisions. The wait carries hints only. Each reader advances its own cursor after applying a valid response.
- Chat starts with `/run`, reads `/live` with `runIds` and `since` and confirms completion through `/events`. A failed commit sets `saveFailed` so the UI can keep the local answer visible. An expired approval, plan or question returns `ok: false` and triggers a refresh.
- Mission detail, events and traces use separate cursors. The client discards replies for a previous selection, drains full trace pages and retries incomplete feeds after completion. See [taskSync.test.tsx](tests/ui/taskSync.test.tsx).

## Tests

`nsh test` runs `cargo test` for `ext/ui-native` (the Rust nshm), then runs the `*.test.ts` and `*.test.tsx` files that import `nsh/test` in parallel, with one headless engine per file. Rust changes trigger a runner rebuild.

### Offline project checks

Start at the repository root with Cargo dependencies and the NSH toolchain cached, and Node.js available. The [bridge test](ext/ui-native/src/project_tests.rs) runs a fake Pi process in a temporary workspace. The [UI tests](tests/ui/project.test.tsx) use ForgeMock. Both run without model credentials.

```sh
cargo test --locked --offline -p forge-store -p forge-project -p forge-codegraph -p forge-verification
cargo test --locked --offline -p forge-protocol desktop_bindings
cargo test --locked --offline -p forge-application workspaces::
cargo test --locked --offline -p forge-mission-runner mission_context_and_verification_follow_the_slot_lease
cargo test --locked --offline --manifest-path apps/desktop/ui/ext/ui-native/Cargo.toml project_routes_share
cd apps/desktop/ui
nsh test tests/ui/project.test.tsx
```

The optional external test uses `@colbymchenry/codegraph` CLI 1.6.7 on `PATH`. It creates `.codegraph/` inside a temporary project, checks search and impact, then moves the index to test fallback. In the app, **项目初始化 → 代码图索引 → 外部 CodeGraph → 初始化** runs `codegraph init --yes --local-only` in the selected folder. Run the test from the repository root.

```sh
codegraph --version
cargo test --locked --offline -p forge-application external_init_search_impact_and_offline_fallback -- --ignored
```

### Headless test conventions

```text
App.test.tsx                 app smoke test (isolated backend, opens ".")
tests/support/forgeMock.ts   createForgeMock / evolutionRoutes / openForge / waitText
tests/unit/*.test.ts         pure TypeScript logic (no app opened)
tests/ui/*.test.tsx          headless UI tests: open the real App with a mocked backend
```

- **Isolation.** `openForge(mock)` overrides `"ui-native"` with the member key `"ForgeApi.request"`. Register fixtures with `mock.set(route, valueOrHandler)` and inspect `mock.calls` or `mock.last(route)`. An unconfigured route throws. Include any follow-up reads a successful action triggers. Use `mock.api` for state tests that exercise the same JSON boundary without opening the app.
- **Entry path:** `open()` resolves its entry relative to the calling test file. `openForge` defaults to `../..` (app root) for tests under `tests/ui/`; `App.test.tsx` passes `"."`.
- **Selectors:** prefer existing `testID`s (`id:nav-team`, `id:settings-tab-evolution`, `id:evolution-override-reason`). `app.texts()` returns the rendered (tailwind `uppercase` applied) text nodes; assert dynamic content with `waitText`/`app.waitUntil` rather than fixed sleeps. Input placeholders are not in `texts()` — wait for `id:` with `app.waitFor` instead.
- **Pure unit tests:** import `test`/`expect` (and optionally `describe`) from `nsh/test` without `open()`. `src/lib/*`, `src/ui/format.ts`, `src/components/evolution/labels.ts`, `src/components/inspector/presenter.ts`, and the pure helpers in `state/attachments.ts`, `components/Composer.tsx` are covered.
- **Focused runs:** `nsh test tests/ui/evolution.test.tsx`, `nsh test --filter "Evolution Center"`, add `-v` for runner logs, `--junit FILE` for CI.
