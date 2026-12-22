---
name: model-check
description: Prove a property that tests rarely reach (concurrency, ordering, retries, state machines, parsers, invariants) with a check that models the real code and can fail.
---
# Procedure
1. State the property and the harm in one plain sentence. Scope it: what is modeled, the bounds (states, steps, data size), and what is left out. Pick the target where a break hurts most and tests rarely reach.
2. Choose the cheapest tool that answers the question and reruns with one command: a model checker over a small model of the design (TLA+/TLC for step ordering and interleavings), a property or fuzz test for input ranges, or a code-level verifier. Prefer a tool the repo can install and run.
3. Keep the model true to the code: names come from the repo, and one indivisible step in the code is one step in the model. Record the covered files and functions and the commit or tree state you confirmed.
4. Declare the check in `.agent/project.toml` as a `[[commands]]` entry with `capability = "model-check"`. `forge verify` (L4/L5), team verification nodes and shift-left verification then run it automatically. Keep the model and a short record (property, bounds, assumptions, covered paths, sync commit) inside the task write scope, for example `.agent/formal/<id>.tla`, `<id>.cfg` and `<id>.md`.
5. Prove the check can fail: on a scratch variant break the guarded code (remove the check, reorder the step, widen a range) and watch the check fail; then revert the scratch change.
6. Findings stay findings. Never weaken the property or the model to make it pass. Report a counterexample as a short sequence of steps in the code's words. Fix code only inside the task write scope.
7. Keep it cheap: one command, a reproducible tool version, and a record of covered files plus the sync commit so later changes can tell drift from a bug (see the verify-sync skill).

Source: adapted from pstack (github.com/cursor/plugins, MIT).
