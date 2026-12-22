# Team mode clean-workspace benchmark

Small real-model comparison of `forge team` vs a single `forge run` on clean temporary
repositories. Every scenario starts from a fresh `git init` + initial commit; no
pre-existing uncommitted changes.

## Setup

- Model: `magpie` / `workbuddy-ai/deepseek-v4.1-flash` (explicit `--provider/--model`).
- Data dir: default `~/.forge` (reuses the configured Pi provider; CLI remembered
  settings at the time: `contextMode=true`, `thinkingLevel=xhigh`).
- Each temp repo has `.agent/project.toml` declaring one verification command:

  ```toml
  [[commands]]
  id = "node-check"
  capability = "test"
  program = "node"
  args = ["check.mjs"]
  ```

  and a `check.mjs` that validates the expected files (`check-both.mjs` for
  `src/a.txt=alpha` + `src/b.txt=beta`; `check-contract.mjs` for
  `src/types.txt=TYPE=widget` + `src/impl.txt=IMPL=widget`).

## Scenarios

| ID | Plan | What it exercises |
|---|---|---|
| team1 | `team1-parallel.json` | 2 independent tasks in parallel, final `--verify L2` |
| team2 | `team2-contract-agent.json` | contract owner + consumer (implicit dependency), `agent: builtin:implementer`, `team_publish`/`team_inbox`, final `--verify L2` |
| team3 | `team3-worktree.json` | 2 parallel tasks with legacy `isolation: worktree` (now routed through LayerFS), merge, final `--verify L2` |
| single1 | `forge run` prompt | one agent asked to create both `src/a.txt` and `src/b.txt`, `--verify L2` |

Example:

```bash
forge team --plan benchmarks/team/team1-parallel.json --workspace /tmp/eval/team1 \
  --max-agents 2 --verify L2 --provider magpie --model workbuddy-ai/deepseek-v4.1-flash
forge run --workspace /tmp/eval/single1 --verify L2 --provider magpie --model workbuddy-ai/deepseek-v4.1-flash \
  "Create src/a.txt containing exactly the text alpha (one line), and src/b.txt containing exactly the text beta (one line). Do not modify other files."
```

## Recorded results (2026-12-22, one sample per scenario)

### Unified LayerFS default (after replacing worktree)

`forge team` with the default `layerfs` isolation on a clean 2-file repo (`src/a.txt=alpha`, `src/b.txt=beta`), `--max-agents 2 --verify L2 --verify-nodes L1`: **29.8s wall, both tasks succeeded, both shift-left L1 checks skipped (no L1 commands), L2 passed, published commit + copied 2 files back**. Earlier rows below were recorded before the LayerFS unification (shared/worktree paths) and remain as baseline comparisons.

| Run | Status | Wall (s) | Model requests | Input tokens | Output tokens | Cache read | Verification | Change set |
|---|---|---|---|---|---|---|---|---|
| team1 (2 parallel) | completed | 5.2 | 9 | 13,076 | 580 | 41,728 | L2 passed | 2 created |
| team2 (contract + agent) | completed | 24.6 | 15 | 12,222 | 1,919 | 73,216 | L2 passed | 2 created |
| team3 (2 worktree) | completed | 10.5 | 14 | 14,626 | 1,425 | 75,008 | L2 passed | 2 created |
| single1 (baseline) | completed | 3.6 | 3 | 6,310 | 353 | 12,928 | L2 passed (cache hit) | 2 created |

Observations:

- For this trivial two-file task the single agent is faster and cheaper than the team
  (3.6 s / 3 requests vs 5.2 s / 9 requests); team value is not throughput on tiny work
  but dependency/contract isolation, parallel worktrees and independent verification.
- team2 needed 10 requests for the contract task because the worker also ran
  `check.mjs` (which fails until the consumer file exists) and published a note; the
  consumer task then took 5 requests.
- team3 confirmed worktree base freezing + copy-back merges with the new conflict check
  (both tasks merged 1 file each) and a clean final verification.

## Failures found and fixed during the benchmark

- `team1` first attempt with `mistral/deepseek-v4-1-flash-1017` hit the 180 s model idle
  timeout with 0 requests (provider queue unavailable at the time); rerun with
  `workbuddy-ai/deepseek-v4.1-flash` succeeded. The failed run remains in `~/.forge`.
- `team2` first attempt failed with `worker completed without any successful
  write_file/edit_file call`: `builtin:implementer`'s `source.edit` alias only mapped to
  `edit_file` (no `write_file`), and the worker fell back to
  `bash -lc "printf ... > src/impl.txt"`, which bypassed `shell_edit_reason` because the
  combined short flag `-lc` was not recognized. Fixed `tool_aliases` (`source.edit`
  includes `write_file`) and the shell guard (combined short flags + inline shell write
  verbs); rerun succeeded.
- The benchmark runs are recorded in the local `~/.forge/forge.db` (4 successful +
  2 failed attempts); temp repositories live under `/tmp` and can be removed.
