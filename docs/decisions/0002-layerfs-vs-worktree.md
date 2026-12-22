# ADR-002: LayerFS vs git worktree for team workspaces

Status: Proposed (evaluation only; no code integration yet)

## Context

Forge's multi-agent Team mode currently runs every worker in the project's shared
workspace and serializes overlapping write scopes (`FileLockManager`). The
repository already contains `WorktreePool` / `WorkspaceManager` and a
`Task.isolation` field, but Team workers always use `"shared"`. We evaluated
[`Ephemeral-AI-Lab/layerfs`](https://github.com/Ephemeral-AI-Lab/layerfs) (v2.0.0,
inspected at `a3845491`) as an alternative isolation and caching layer.

## What LayerFS provides

- Versioned filesystem with Projects, Branches, Commits, diff/merge/publish and
  file-level history; a Store is SQLite or PostgreSQL on a machine.
- Workspaces mount a Branch into a Sandbox and run commands there (`workspace exec`);
  on macOS the built-in `macos-host` machine uses host processes plus a loopback NFS
  mount served by a per-Store daemon. Other machines: docker, apple-container, lima.
- `file` API for read/write/edit/apply/list/glob/grep; `branch merge` / `.lww`
  conflict rules; `workspace commit`, `status`, `changes`.
- CLI (`layerfs`), Node (`@layerfs/node`, Node 22), MCP server.

## Why we do not replace worktree with LayerFS now

1. **External runtime and lifecycle**: LayerFS is a separate binary/daemon with a
   home directory, Stores and mounted workspaces; Forge's `ToolGateway`,
   `run_command`, and verification all assume plain POSIX paths and system `git`.
   Integrating it means owning daemon lifecycle, mounts, cleanup, and failure modes
   in the macOS desktop app.
2. **Git semantics differ**: LayerFS has its own commit/branch/merge history. Our
   verification fingerprint, `forge workspace --worktree`, change sets and existing
   git-based workflows rely on git; running git inside a LayerFS workspace needs a
   defined bridge/upstream strategy.
3. **Maturity/durability**: v2.0.0 is source-only, its release gates were waived by
   the owner, the README states no power-loss durability claim yet, and the
   limitations page notes unfinished areas (e.g. binary reads via `file.read`).
4. **Lowest-risk path already exists**: wiring `Task.isolation = "worktree"` to the
   existing git worktree primitives plus APFS `clonefile` for build/dependency
   caches solves the immediate Team concurrency/merge need without a new daemon,
   and keeps the shared-workspace fast path for small non-conflicting tasks.

## Decision

- Keep git worktree (and shared workspace) as the supported Team isolation backends
  for now. Do not add LayerFS as a dependency in this round.
- Before any future worktree integration, fix `WorktreePool::release` (it uses
  `try_lock` and can silently leak a slot), define per-task commit/ChangeSet and a
  DAG-ordered integration/merge step, and add cache reuse for ignored build dirs.
- Introduce a `WorkspaceBackend` seam (`shared` / `git-worktree` / future `layerfs`)
  when the second real backend lands; do not hard-wire a filesystem backend into
  the scheduler or `ToolGateway`.
- Revisit LayerFS when it has a release with durability guarantees and a stable
  macOS sandbox/mount story; run a spike behind the seam (one project, two workers,
  merge + verification) before committing to it.

## Consequences

- Team runs stay on the shared workspace today; overlapping writers remain
  serialized by write-scope leases.
- Worktree + APFS clone caching remains the planned low-risk isolation upgrade.
- LayerFS is tracked as an optional future backend, not an immediate replacement.


## Update (2026-12-22): LayerFS adopted for unified team isolation

The team workspace backend was migrated from git worktree to LayerFS v2.0.0
(host mode on macOS, loopback NFSv3). `crates/forge-workspace/src/layerfs.rs`
implements `LayerFsRun` (project init/sync → per-task Branch fork → host Workspace
mount → commit → merge into a per-run integration Branch → publish `main` → copy
changed files back) plus a `layerfs` `WorkspaceBackend` adapter. CLI `forge team`,
the desktop team bridge and `forge run --worktree` all use it; `isolation: "layerfs"`
is the default and legacy `worktree` plans route through LayerFS while `shared`
remains an explicit opt-out.

Operational notes from the migration:

- LayerFS v2.0.0 is source-only: build `layerfs` + `layerfs-daemon` and expose them
  via `PATH` or `FORGE_LAYERFS_BIN`; Store/home state lives under
  `$FORGE_DATA_DIR/layerfs` (`LAYERFS_ROOT`).
- `.git` is hidden in LayerFS projects (`project hide-path /.git`): on macOS host
  mode a live `.git` directory on the NFS mount stalls Pi model requests and makes
  `workspace unmount` return EBUSY. The real workspace keeps git; LayerFS workspaces
  are non-git trees.
- Workspace changes are synced from the real workspace before a run (snapshot diff →
  `file apply` on a sync branch → publish), and copied back to the real workspace at
  run end; per-task verification (`--verify-nodes`) runs shift-left inside each task
  workspace before commit/merge.
- LayerFS `/.lww` rules and three-way merge replace the old worktree all-or-nothing
  copy-back; conflicts fail the task with paths and trigger the existing single retry.

The legacy git-worktree code was removed in the same change: `WorkspaceManager`
worktree helpers (`create_worktree`, `remove_worktree`, `worktree_path`,
`prepare_worktree`, `worktree_changed_files`, `merge_worktree_changes`),
`WorktreePool`, `GitWorktreeBackend` and the worktree-only `link_references`
helper are gone; `default_backend_ids()` is `layerfs / native-clone / shared`.
The internal Fabric logical layers (`VirtualWorkspace`, `forge fabric layer`,
GraphOverlay, Lab candidate materialization) are a separate feature and remain.
