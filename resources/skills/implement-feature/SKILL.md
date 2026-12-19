---
name: implement-feature
description: Implement a scoped change with safe edit and verification practice.
---
# Procedure
1. Re-read each file immediately before editing and pass the fresh sha256 expected_hash.
2. Keep changes inside the task write scope. Request a scope change instead of editing outside it.
3. After edits, run the smallest meaningful verification (forge verify or declared test command).
4. Report what was verified and what was not.
