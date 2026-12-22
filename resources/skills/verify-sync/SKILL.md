---
name: verify-sync
description: Bring a declared model check back in line with the code after changes - rerun, classify drift versus bug, replay the counterexample, and move the sync record only after confirming.
---
# Procedure
1. Find the check: `.agent/project.toml` commands with `capability = "model-check"` and the model, property, bounds, covered files and sync commit recorded beside them. If none exists, stop and point at the model-check skill.
2. Run it unchanged first and record the result. A pass only means the old description still holds; a failure can be drift in the check or a bug in the code until you inspect the code.
3. Read every change to covered files and functions since the recorded sync commit or state, including renamed or moved code and new code that touches the guarded state. Classify each change:
   - no effect on what the check describes;
   - the model no longer describes the code (a step split or merged, a branch or path added, a range changed): update the model;
   - the promise changed on purpose, with evidence in the commit message, docs or tests: update the property and cite that evidence;
   - the promise may be broken: treat a failure as a bug candidate.
4. Update from the code, not from the result. Keep one indivisible code step as one model step and write the update before rerunning. Never weaken a property to make it pass.
5. Rerun and judge. On a pass, break the new code the way the property guards against and confirm the check still catches it, then revert the break. On a failure, replay the counterexample step by step against the real code: if every step can happen, it is a bug (report it in the code's words); if not, fix the model and say what was wrong.
6. Move the coverage record and sync commit forward only after you confirm the check describes the current code and can fail. Report each check's outcome (in sync / updated / bug / blocked), the evidence, and what is still uncovered.

Source: adapted from pstack (github.com/cursor/plugins, MIT).
