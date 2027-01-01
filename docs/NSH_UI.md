# NSH UI Contract

The macOS desktop in `apps/desktop/ui` calls `api(route, body)` → `ForgeApi.request` → the embedded Rust handler. Declare every route in `src/api.ts` or `src/api/`. `Routes` supplies the types for the client and `tests/support/forgeMock.ts`. An unconfigured route throws. Follow the [binding workflow](../apps/desktop/ui/README.md#route-contracts) for shared Rust DTOs. See [Extending the desktop](ARCHITECTURE.md#extending-the-desktop).

## Project initialization

- The composer’s **项目初始化** action and the new-chat card share `ProjectDialog` and `createProjectSetup`. Bootstrap, folder selection, recent projects and history use `activateProject` in `src/state/settings.ts`. Batch cache invalidation, project selection and overview activation. Compare both project ID and canonical root. Reopening the same folder explicitly rechecks it. Repeated bootstrap reads reuse the selection. Chat stays available while indexing. **描述要创建的项目** fills the draft.
- `/project/prepare {projectId, action?, provider?, module?, collapsed?}` and `/project/status {projectId}` return `ProjectOverview`. Use `start`, `pause`, `resume`, `rebuild` or `check` as requested. Show command sources, working directories and tool availability. Execution results come from `/verify`. Keep the preferred `provider` separate from `activeProvider`. Only **外部 CodeGraph → 初始化** sends `externalInit` to create `.codegraph/`. Context Mode has a separate search cache.
- For `unavailable`, offer retry or **重新定位** via `/pick_project` → `/project/rebind {projectId, path, replacement}`. Relocation retains the ID. When `replaced` is true, **作为新项目打开** requires confirmation before sending `replacement: true`. Refresh both records with `/bootstrap {listsOnly: true}`. Select the returned project only if the request still owns the view. Render detached roots as **原目录已解绑**.
- Only **项目结构 → AI 解读** invokes `/project/analyze` with the selected model and thinking level. Check the project, graph revision and original draft before applying the editable reply. **存入项目知识** explicitly saves it via `/knowledge_add`. Reset memory lists, manifest and editor on workspace changes. Discard late reads and write feedback across A → B → A.
- Preview an append to `AGENTS.md` or an edit to `.agent/project.toml` via `/project/rules/preview {projectId, target, content}`. Show the returned `diff` in `DiffView`. On **确认写入**, send the same payload and `expectedHash` to `/project/rules/apply`. Edits and failed writes invalidate the preview. Keep the draft on failure and run `check` on success. See [project tests](../apps/desktop/ui/tests/ui/project.test.tsx).

## Change notifications

`startTaskSync` waits for active runs, a Mission or a watched project, including during idle chat. `/sync/wait` accepts `{runs, mission, project?, since?, waitMs}` and returns `{version: {epoch, runs, mission, trace, project?}, timedOut}`. Rust checks the latest version after subscribing and caps waits at five seconds. The first call returns a baseline. Counters are process-local hints. A new host epoch requires fresh live revisions and a project `start`. Keep that requirement across failed reads and wait-loop restarts.

Batch rapid changes for 100 ms. Reconcile runs and Missions about every two seconds. Read project status on a project wake, during preparation and after errors. Stop watching an unavailable directory. Check selection, request order, ID and root before accepting an overview. Compare `generation` then `updatedAt` within the current baseline. On wait failure, read directly and retry the wait with a delay of 250 ms to two seconds. Advance each cursor from successfully applied data. See `tests/ui/taskSync.test.tsx`.

## Chat

- `/bootstrap` loads projects, recent runs, missions, models, providers, settings and live frames. Use `{listsOnly: true}` after a run finishes to refresh just projects and runs. `/open_project` opens the selected workspace.
- `/task/delete` cancels local work, acquires the session locks and rechecks the run IDs before deleting the thread. A busy session or changed task requires a retry.
- `/run` returns `{runId, threadId, sessionId}`. The session is exclusive until the turn finishes. `/thread/compact` uses the same session lock. Approvals, plans, questions and cancellation use `/approve`, `/plan/decide`, `/answer` and `/cancel`. For expired inputs (`ok: false`), show the expiry and refresh the selected run.
- `/live` accepts `{runIds: ["a", "b"], since: {a: 4}}`. A response like `{runs: {b: {...}}, unchanged: {a: 950}}` gives elapsed milliseconds for an unchanged active run. Send only revisions the client holds. A changed run carries its full snapshot and revision. A terminal frame repeats until the client stops requesting that run. Omitting `runIds` requests the full map for older clients.
- Apply replies only to still-active IDs in the request. Confirm terminal or absent runs through `/events {run_id}`. `saveFailed: true` keeps the unsaved answer visible while it is in the live cache. On reopen, request `/live` first, then load `/events` so the transcript includes any completion visible in the live frame. `/verify` records verification against the captured run.

## Team missions

On opening a historical Mission, check the detail request and ID, then select the owning project. Refresh the project list if needed. A project switch resets Mission cursors, so restore the validated selection before applying detail and loading its feeds.

`/mission/list` returns summaries. `/mission/detail {id, sinceSeq?}` returns `{changed:false, lastSeq}` for an unchanged cursor, or a `mission`. `/mission/events` and `/mission/trace` have independent `since` cursors. Deduplicate by event sequence and trace ID. Request the next page after a full trace page. Retry missing events until the cursor reaches the detail sequence, including after completion. On transition to a terminal state, read the trace again on the next trace wake or reconciliation. Selection changes invalidate requests including A → B → A. A command targets the visible mission only when the selected ID matches. Its reply cannot navigate back after the user switches away.

## Engineering

Send `projectId` alongside `workspace` for `/run`, `/verify`, `/project/tree`, `/file/content` and `/mentions`. Graph routes use `project_id`. Pass the selected `SymbolInfo` and search revision to `/graph/context`, then the resolved symbol and context revision to `/graph/impact`. When ambiguous, ask for a path and line. Insert symbol mentions as `@path:line#name` with each path segment percent-encoded.

The open graph page reloads on project ID, root, `activeProvider` or published `revision` changes. Keep the query when a new graph is published, clear stale details and ignore progress-only updates.

`/fabric/capture` snapshots a selected project. `/fabric/layer/fork` creates a virtual layer. `/lab/candidate/create` and `/lab/candidate/build` prepare and package a desktop candidate. Track the returned build job via `/evolution/job/status`. The approval and rollback controls use `/lab/promote` and `/lab/rollback`.
