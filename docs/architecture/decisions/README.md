# Architecture Decision Records (Forge 2.0)

These 24 decisions are adopted as the target architecture for Forge. Status reflects this
implementation round (see [`docs/FORGE_2_0.md`](../../FORGE_2_0.md) and
[`docs/FORGE_ADVANCED.md`](../../FORGE_ADVANCED.md) for the per-batch map; completion
contracts are in [`docs/decisions/0005-advanced-completion.md`](../../decisions/0005-advanced-completion.md)).

| ADR | Decision | Status |
|---|---|---|
| ADR-001 | Forge is an independent AI engineering team system, not a Pi plugin | Accepted (existing boundary) |
| ADR-002 | NSH owns interaction, Rust owns control, Pi owns inference | Accepted |
| ADR-003 | Agent Definition, Instance and Session are separate objects | Accepted — implemented (`agent_definitions`/`agent_revisions`, `agent_instances`, Pi session id linked) |
| ADR-004 | Team Definition and Team Instance are separate objects | Accepted — implemented (`team_definitions`/`team_revisions`, `team_instances`) |
| ADR-005 | Conversation and Run are separate objects | Accepted — Conversation/Message persisted; Run links to conversation via `active_runs` |
| ADR-006 | Task and Worker are separate | Accepted — existing scheduler/WorkerPool; AgentInstance assigned per task |
| ADR-007 | Worker and workspace are separate | Accepted — workspace backends decoupled; team worktree path still uses `WorkspaceManager` |
| ADR-008 | Workflows compile to a unified IR | Accepted — not implemented yet (contract/plan graph remains TaskGraph) |
| ADR-009 | Contract-ready scheduling | Accepted — frozen contracts ready; non-frozen consumer→owner dependency; live updates deferred |
| ADR-010 | Actor holds state; long tasks run asynchronously | Accepted (existing scheduler actor + async executor) |
| ADR-011 | All engineering side effects pass through Rust Gateway | Accepted — ToolGateway, write scope, BLAKE3 conflict guard, path canonicalization |
| ADR-012 | CodeGraph is core engineering intelligence infrastructure | Accepted — provider boundary + local provider + tools; incremental/semantic providers deferred |
| ADR-013 | workspace backend is replaceable | Accepted — `forge-workspace` isolates Mission writes with LayerFS (host mode, default when installed) and writes back through the merge journal; without it, or with `shared`, attempts write the project directory. The APFS slot pool, `WorkspaceBackend` trait and git-worktree backend were removed (see ADR-002 update) |
| ADR-014 | Build isolation and source isolation are separate concerns | Accepted — worktree isolation + resource coordinator/build fingerprint; integration deferred |
| ADR-015 | Verification selects checks by real impact | Accepted — plan/check cache + `action_graph` test-impact mapping and snapshot-keyed action fingerprints |
| ADR-016 | Evidence decides success, not agent claims | Accepted — submit_result status, implement-without-edit failure, verification gates; broader evidence store deferred |
| ADR-017 | Share engineering facts, not full session history | Accepted — FactStore, ContextPack, structured handoffs, blackboard; worker-loop consumption deferred |
| ADR-018 | Knowledge, skills, agents and teams are versioned | Implemented core — agents/teams revisions, knowledge/experience activation, skill overlay revisions + generic config artifacts |
| ADR-019 | Self-evolution uses Candidate → Experiment → Promotion | Implemented core — `0019` + `EvolutionService`/CLI + NSH 进化中心 |
| ADR-020 | Evolution cannot auto-expand permissions or weaken independent evaluation | Accepted as policy; promotion gate requires paired evidence + explicit approver; no auto-promotion |
| ADR-021 | Forge can develop itself in an isolated candidate environment | Implemented core — `0020` LabService isolated slots/bundles, real sandboxed self-build, Pi runtime dist fallback, independent `LabHarness` with OS sandbox option |
| ADR-022 | Technology providers are adopted based on measurements | Accepted — local CodeGraph + `LabHarness`/independent fixtures + action graph; real-provider benchmarks opt-in |
| ADR-023 | All frontend interactions use a unified Application API | Partially adopted — CLI uses services; NSH routes `/fabric|/graph|/evolution|/lab` added; agent/team/conversation routes still CLI-first |
| ADR-024 | Local-first with optional remote host | Accepted — local-first + existing token-auth HTTP host; remote hardening deferred |
