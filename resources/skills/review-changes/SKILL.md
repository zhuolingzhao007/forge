---
name: review-changes
description: Review code changes for correctness, scope and test quality.
---
# Procedure
1. Compare the diff against acceptance criteria, not style preferences.
2. Find what the change could break beyond the diff: callers, wire formats, DB columns, concurrent state, code three hops downstream. Grep finds callers; the breakage grep misses is the job.
3. Prove each claimed risk by running the real code when cheap (test, repro script, command output). Report only findings backed by evidence; list what you checked and cleared, and what you could not verify.
4. Flag only issues with concrete evidence (path, line, counterexample).
5. Separate blockers from warnings and suggestions.
6. State checks you could not perform.
