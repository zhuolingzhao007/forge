# Forge desktop UI (macOS)

Build the Pi runtime from the repository root using the [setup instructions](../../../README.md#build--test). Run these commands in `apps/desktop/ui`.

```sh
nsh check
nsh test
nsh run .
```

`App.tsx` registers pages. `src/store.ts` composes feature state from `src/state/`. `src/api.ts` sends JSON through `ForgeApi.request` to the Rust bridge in `ext/ui-native/src/lib.rs`. The bridge is a path dependency in `nsh.json`. NSH generates declarations in `.nsh/types` and builds the native module separately from the root Cargo workspace.

- Chat uses `/run` to start, `/live` with `runIds` and `since` to poll, then `/events` for persisted details. Use `saveFailed` to display a locally retained answer after a failed commit.
- Mission selection guards both responses and commands with the selection that issued them. The detail, event and trace routes maintain separate cursors. Keep project changes and delayed responses covered in tests.
- Run one NSH command at a time. The development host reloads TSX and rebuilds Rust in place. `scripts/restart-ui.sh` from the repository root triggers a rebuild on the existing host or launches one. Use `--force` only to recover a stuck host.

## Tests

`nsh test` runs two layers: `cargo test` for `ext/ui-native` (the Rust nshm), then every `*.test.ts` / `*.test.tsx` file that imports `nsh/test` (headless, one engine per file, run in parallel). Warm runs take a few seconds; the first run after a Rust change rebuilds the headless runner (~25-30s).

```text
App.test.tsx                 app smoke test (isolated backend, opens ".")
tests/support/forgeMock.ts   createForgeMock / evolutionRoutes / openForge / waitText
tests/unit/*.test.ts         pure TypeScript logic (no app opened)
tests/ui/*.test.tsx          headless UI tests: open the real App with a mocked backend
```

- **Isolation:** UI tests never touch the Rust backend or `~/.forge`. `openForge(mock)` passes `modules: { "ui-native": { "ForgeApi.request": ... } }` to `open`, so every `api(route, body)` call is answered by `mock.routes` (unknown routes answer `{}`) and recorded in `mock.calls`. Use `mock.set(route, valueOrHandler)` to change a response mid-test and `mock.last(route)` to assert the request body. The member-style key `"ForgeApi.request"` is required; replacing the whole `ForgeApi` export does not work.
- **Entry path:** `open()` resolves its entry relative to the calling test file. `openForge` defaults to `../..` (app root) for tests under `tests/ui/`; `App.test.tsx` passes `"."`.
- **Selectors:** prefer existing `testID`s (`id:nav-team`, `id:settings-tab-evolution`, `id:evolution-override-reason`). `app.texts()` returns the rendered (tailwind `uppercase` applied) text nodes; assert dynamic content with `waitText`/`app.waitUntil` rather than fixed sleeps. Input placeholders are not in `texts()` — wait for `id:` with `app.waitFor` instead.
- **Pure unit tests:** import `test`/`expect` (and optionally `describe`) from `nsh/test` without `open()`. `src/lib/*`, `src/ui/format.ts`, `src/components/evolution/labels.ts`, `src/components/inspector/presenter.ts`, and the pure helpers in `state/attachments.ts`, `components/Composer.tsx` are covered.
- **Focused runs:** `nsh test tests/ui/evolution.test.tsx`, `nsh test --filter "Evolution Center"`, add `-v` for runner logs, `--junit FILE` for CI.