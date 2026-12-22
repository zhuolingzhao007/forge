# Forge desktop UI (macOS only)

This NSH app targets the macOS native host (`nsh run .`). There is no web target: the native bridge
(`ext/ui-native`) links Rust crates such as tokio and SQLite that do not compile to wasm, so the
`--target web` examples below are template documentation and are not used for Forge.

A TSX app extended with Rust. `App.tsx` is the app (split it into modules under `src/` as it grows), and its Rust lives
in `ext/`: `ext/ui-native` is an [nshm](https://nsh.dev/docs/nshm) of the app's own, listed in `nsh.json` `"dependencies"` by
path, whose `#[native_module("ui-native")]` exports a component (`Badge`), a module (`Format`) and a class
(`Counter`) that `App.tsx` imports from `ui-native`.

```text
App.tsx              the entry
src/                 the app's TSX modules
ext/                 the app's Rust: one nshm crate per directory
└── ui-native/
    ├── Cargo.toml
    └── src/lib.rs
nsh.json             "dependencies": { "ui-native": { "path": "ext/ui-native" } }
```

Add another crate with `cargo new --lib ext/<name>` and `nsh add --path ext/<name>`.

```sh
nsh run                      # this machine's backend; --target ios, android, web, macos, linux, windows or gpui
nsh check                    # type checks App.tsx against the declarations generated from it
nsh test                     # App.test.tsx, headless (cargo test in ext/<crate> for the Rust); --target to run it on a platform
nsh package --target web     # or ios, android, macos, linux, windows
```

`nsh` describes the crate's exports with a small program of the crate and builds the app's hosts with it linked in.
TSX edits are hot updates; Rust edits rebuild while the app keeps running and are applied in place (do not restart the host for code changes; `scripts/restart-ui.sh --force` is only for a stuck host). The first build writes the crate's TypeScript declarations into
`.nsh/types/ui-native.d.ts`, doc comments included.

A function or a member runs the way its Rust signature says: one that is not `async` runs inside the TSX call and
returns its value (`Format.times(2)`, `counter.count`); an `async fn` returns a Promise and runs as a task with NSH's
services; a module function taking `cx: &mut ModuleCx` reaches the platform in order with the UI and returns a Promise.
Register more in `ext/ui-native/src/lib.rs` with `registry.register::<…>()` (components), `registry.module::<…>()` and
`registry.class::<…>()`.

The `nsh` commands build the app's hosts with the nshm linked in, from the NSH crates its `Cargo.toml` depends on: crates.io's at the version of the
`nsh` you run (keep the `nsh-*` dependencies at that version when you upgrade `nsh`), or an NSH checkout's by path.

## A title bar of your own

The window keeps the system's title bar. To draw your own in its place (the window's background up to its top edge,
your controls beside the window's), hide the system's and lay out a `TitleBar` row at the top: it moves the window
and keeps its content clear of the window controls where it meets them, so a bar over each pane of a split view only
steps aside on the pane at the window's edge.

```tsx
import { mount, Text, View } from "nsh";
import { TitleBar } from "nsh/base";
import { Window } from "nsh/desktop";

mount(() => (
  <Window id="main" titleBar={{ style: "hidden" }}>
    <View class="flex-1">
      <TitleBar class="h-11 border-b border-border">
        <Text class="px-3 font-semibold">ui</Text>
      </TitleBar>
    </View>
  </Window>
));
```

Its own padding goes on a view inside it; see [TitleBar](https://nsh.dev/elements/title-bar).

NSH-generated files stay in `.nsh/`: runner sources in `.nsh/rust/` and default packages in `.nsh/out/`.
Cargo keeps its normal `target/` directory and respects your existing `CARGO_TARGET_DIR`.

Use the cached Cargo fork (`~/.cargo/bin/cargo`) in PATH for fast shared builds: `PATH="$HOME/.cargo/bin:$PATH" nsh run .`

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
- **Selectors:** prefer existing `testID`s (`id:nav-evolution`, `id:promote-<id>`, `id:evolution-override-reason`). `app.texts()` returns the rendered (tailwind `uppercase` applied) text nodes; assert dynamic content with `waitText`/`app.waitUntil` rather than fixed sleeps. Input placeholders are not in `texts()` — wait for `id:` with `app.waitFor` instead.
- **Pure unit tests:** import `test`/`expect` (and optionally `describe`) from `nsh/test` without `open()`. `src/lib/*`, `src/ui/format.ts`, `src/components/evolution/labels.ts`, `src/components/inspector/presenter.ts`, and the pure helpers in `state/attachments.ts`, `components/settings/draft.ts`, `components/Composer.tsx` are covered.
- **Focused runs:** `nsh test tests/ui/evolution.test.tsx`, `nsh test --filter "Evolution Center"`, add `-v` for runner logs, `--junit FILE` for CI.