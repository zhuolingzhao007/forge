# Nested instruction files (AGENTS.md / CLAUDE.md)

## Discovery

- Root files (always loaded first): `AGENTS.md`, `CLAUDE.md`, `.agent/memory.md`.
- Nested `AGENTS.md` / `CLAUDE.md` are discovered recursively up to depth 6, skipping dot dirs and `node_modules`, `target`, `dist`, `build`, `vendor`, `out`, `.nsh`, `.codegraph` (max 60 candidates).
- Names are repo-relative paths, e.g. `packages/foo/AGENTS.md`; duplicates (identical content) are skipped.

## Budget (why 8000 chars per file was naive)

Old behaviour: every file got up to 8000 chars with blind head/tail truncation and a flat 16000 total.

New layered budget:

| Layer | Limit |
|---|---|
| Root rule file | 8000 chars (memory uses index+recent mode) |
| Each nested file | 3000 chars |
| All nested files | 6000 chars |
| Overall per prompt | 16000 chars (in mission context builder further capped at ~8000 for rules) |

Long files are not simply truncated:

1. `strip_instruction_noise`: remove HTML comments, trailing spaces, repeated lines, collapse blank lines.
2. If it fits → `full`.
3. Otherwise keep headings + normative lines (`must/should/never/do not/always/required` and `禁止/必须/不要/不能/务必/注意/一律/严禁/约定/不得`) with `…（省略 N 行）…` markers → `compressed`.
4. Fallback to head+tail truncation → `head_tail`.

## Smart use of nested files

- **Chat** (`project_instruction_items_for`): extracts path-like tokens from the prompt (`@a/b.ts`, `dir/file`, etc.), includes root files plus nested instructions whose directory is an ancestor of any mentioned path. Remaining nested files are exposed through a compact index (`project-instructions-index`, ≤ 1800 chars) so the agent can `read_file` on demand.
- **Mission planner/worker** (`runner::project_context`): relevant paths = active task `writeScope` + `readScope` + path tokens from the objective and follow-up messages. Ancestor instructions are injected; the nested index is always appended.
- No relevant paths: the shallowest 3 nested files are included, others are indexed.
- `nested_instruction_index` lists `path — first line` for every discovered nested file (≤ 1200 chars).

## Memory page

`/knowledge` (Memory Center) uses `workspace_instruction_files`, so nested files show up there with their mode/truncation state.
