# Sanguo benchmark plan and recorded baseline

The Execution Engine 2.0 benchmark matrix (from the design document) uses the Sanguo
migration as the realistic workload. Fixtures are checked in as *definitions* here; the
large live Sanguo repository and model credentials remain outside this repository.

## Fixtures

| ID | Name | What it exercises |
|---|---|---|
| 01 | large-json | 285 KB single-line `baye_data.json`; inspect/query_json vs read_file |
| 02 | legacy-reference | `.ref/swift-legacy` read-only reference access from a worktree |
| 03 | nsh-reactivity | NSH TSX state/props/computed patterns and tests |
| 04 | canvas-map | map rendering/asset/collision probe loop |
| 05 | native-storage | save/load through native storage or file persistence |
| 06 | component-contract | frozen backend contract + UI consuming it |
| 07 | parallel-tests | concurrent `nsh test` / simulator resource contention |
| 08 | incremental-integration | worktree merge + verification after incremental changes |
| 09 | worker-recovery | worker failure/retry + handoff to dependent task |
| 10 | full-feature | end-to-end feature slice across UI + Rust core |
| 11 | full-migration | whole-app migration (approximate, long-running) |

## Variants

`baseline`, `resource-management`, `source-tools`, `shared-context`, `contract-first`,
`incremental-verification`, `worker-pool`, `optimized`.

Record for every run: accuracy/acceptance pass, model requests, input/output tokens,
wall time, critical-path length, build/verify time, rework, duplicate reads, probes.
`forge run profile <run-id>` emits these; `forge run compare <baseline> <candidate>`
emits deltas.

## Pre-refactor approximate baseline (Sanguo refactor, earlier session)

These numbers were observed before the Execution Engine 2.0 changes and are **not
reproducible run-to-run** (model nondeterminism, provider rate limits, and the Sanguo
working tree evolved during the session). They are kept as an approximate baseline only.

| Metric | Observed |
|---|---|
| Successful worker calls | 15 (plus restarts/retries) |
| Cumulative worker time | 6767 s |
| Model requests | 692 |
| Input tokens | ~3.34 M |
| Output tokens | ~580 k |
| Per-worker requests | ~46 |
| Observed DAG depth | 9 |
| Known waste | stalled 285 KB JSON read, repeated probe loops (one worker >21 min), concurrent `nsh test` cache contention, orphaned test process, duplicated worker exploration |

Deterministic unit/integration evidence for the new mechanisms lives in the crate tests:
`forge-environment` (process supervisor/reconcile, resource coordinator, references,
preflight), `forge-intelligence` (facts, contracts, probes/progress, diagnostics, handoff,
worker pool, model router, output classification, variant scoring, build fingerprint,
in-flight dedup), `forge-tools` (source tools, read dedup, probe limit, cache guard),
`forge-verification` (check-level cache, diagnostics), and `forge-observability`
(profile/waste/critical path/compare).

## Team mode clean-workspace benchmark

See [`team/README.md`](team/README.md) for the small real-model `forge team` vs single
`forge run` comparison (parallel, contract+agent, worktree isolation) on fresh temp
repositories, including recorded wall time / requests / tokens and the two defects the
benchmark exposed and fixed (`source.edit` missing `write_file`; `bash -lc` combined
flag bypassing the shell-edit guard).
