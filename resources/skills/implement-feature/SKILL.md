---
name: implement-feature
description: Implement a scoped change with safe edit and verification practice.
---
# Procedure
1. Re-read each file immediately before editing and pass the fresh sha256 expected_hash.
2. Keep changes inside the task write scope. Request a scope change instead of editing outside it.
3. Make the smallest change that solves the problem. Delete before adding; no speculative abstractions, options or "for later" code.
4. Fix root causes, not symptoms: reproduce first, trace the fault to the first place the system went wrong and fix it there. Never hide a bug behind a guard, retry or swallowed error.
5. Validate external input once at the boundary and parse it into a typed value; model the domain so invalid states cannot be represented, then trust the types inside.
6. Work in small verifiable units: run the narrowest check that proves each unit before moving on.
7. Tests assert observable behavior, not internals. Write the failing regression test first when it is cheap.
8. Prove it works: run the real thing (tests, CLI, app, inspect the diff and real output), not a proxy. After edits, run the smallest meaningful verification (forge verify or declared test command).
9. Report what was verified and what was not.
