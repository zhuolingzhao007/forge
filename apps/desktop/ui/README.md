# Forge desktop UI (macOS)

Build the Pi runtime from the repository root using the [setup instructions](../../../README.md#build--test). Run these commands in `apps/desktop/ui`.

```sh
nsh check
nsh test
nsh run .
```

`App.tsx` registers pages. `src/store.ts` composes feature state from `src/state/`. `src/api.ts` sends JSON through `ForgeApi.request` to the Rust bridge in `ext/ui-native/src/lib.rs`. The bridge is a path dependency in `nsh.json`. NSH generates declarations in `.nsh/types` and builds the native module separately from the root Cargo workspace.

Run one NSH command at a time. The development host reloads TSX and rebuilds Rust in place. `scripts/restart-ui.sh` from the repository root triggers a rebuild on the existing host or launches one. Use `--force` only to recover a stuck host.

## Route contracts

Register each request and response in [src/api.ts](src/api.ts) or its [domain modules](src/api). The client and [ForgeMock](tests/support/forgeMock.ts) derive route names, arguments and results from `Routes`. Use `Route` for required payloads and `Query` for optional ones. Keep flexible data confined to the specific JSON field that needs it. The native handler validates incoming values, including requests from older clients.

Rust defines shared chat, Mission, sync and graph types in [forge-protocol](../../../crates/forge-protocol/src/desktop.rs). After changing a shared type, run the following from the repository root and commit [generated.ts](src/api/generated.ts) with the source change.

```sh
FORGE_UPDATE_BINDINGS=1 cargo test -p forge-protocol desktop_bindings
```

The regular Rust test compares the checked-in declarations against the Rust types. `nsh check` checks route usage and the invalid calls in [apiContracts.ts](tests/support/apiContracts.ts).

## Incremental updates

- [Task sync](src/state/polling.ts) waits on `/sync/wait` while a run or Mission needs updates. The [native bridge](ext/ui-native/src/ui_sync.rs) returns a process epoch and counters for runs, Mission state and traces. A wake triggers the affected reads. The desktop batches bursts over 100 ms and reconciles about every two seconds to catch changes from other instances.
- On a failed wait, the client reads current data and retries with a delay of 250 ms to two seconds. A new epoch invalidates cached run revisions. The wait carries hints only. Each reader advances its own cursor after applying a valid response.
- Chat starts with `/run`, reads `/live` with `runIds` and `since` and confirms completion through `/events`. A failed commit sets `saveFailed` so the UI can keep the local answer visible. An expired approval, plan or question returns `ok: false` and triggers a refresh.
- Mission detail, events and traces use separate cursors. The client discards replies for a previous selection, drains full trace pages and retries incomplete feeds after completion. See [taskSync.test.tsx](tests/ui/taskSync.test.tsx).

## Tests

`nsh test` runs two layers: `cargo test` for `ext/ui-native` (the Rust nshm), then every `*.test.ts` / `*.test.tsx` file that imports `nsh/test` (headless, one engine per file, run in parallel). Warm runs take a few seconds; the first run after a Rust change rebuilds the headless runner (~25-30s).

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
