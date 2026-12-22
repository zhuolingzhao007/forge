---
name: plan-changes
description: Plan a change before implementation: name the data shape and interfaces, then split work into verifiable tasks.
---
# Procedure
1. Restate the goal in the project's exact terms and make assumptions explicit in the objective and acceptance criteria.
2. Trace every system the change touches and name the data shape first: types, signatures and module boundaries. Prefer the shape where each piece of state has one owner, each task has one supported way, and callers need to know least. Sketch two shapes when the design is contested.
3. Split the work into small tasks that each end in a checkable state. Put the riskiest unknown and the verification harness first.
4. Give every task a disjoint write scope, concrete acceptance criteria, and the check that proves it against the real artifact.
5. Make shared contracts explicit (owner, paths, consumers) instead of leaving cross-task assumptions implicit.
6. For concurrency, ordering, retries, state machines, parsers or invariants that tests rarely reach, add a verify task that states the property, bounds and covered files: give it a `verify:L4` or `verify:L5` skill id to run Forge's verification engine (including declared model-check commands), or the `model-check` skill with write scope for the model and its record.
7. Skip the sketch for mechanical work whose shape is already fixed; do not invent steps the goal does not need.
