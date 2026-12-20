# 0004 — Advanced foundation contracts (Forge Fabric / Evolution / Lab round 1)

- **Context**: The Advanced Architecture document proposes new crates (`forge-cas`,
  `forge-graph`, `forge-fabric`, `forge-evolution`, `forge-lab`) and BLOB content ids.
  The repository already has `forge-artifacts` (BLAKE3 CAS with `objects/b3/...` and a
  TEXT hex `content_id`), `forge-codegraph`, `forge-workspace` backends,
  `forge-observability` waste analysis and `forge-evaluation` fixtures.
- **Decision**:
  - Reuse and extend existing crates instead of creating parallel CAS/graph stacks.
  - `ContentId` is a 32-byte BLAKE3 digest in memory and lowercase hex TEXT in
    SQLite, matching `artifacts.content_id`; `cas_objects` is the shared metadata
    index and `artifacts` remains the user-facing artifact metadata layer.
  - Snapshots store tree/blob objects in the same `objects/b3/` namespace; tree
    encoding is deterministic binary (`FORGETREE\x01`, length-prefixed, sorted).
  - Execution manifests are immutable and sealed with a canonical BLAKE3
    fingerprint; unavailable data stays `None`/empty with an explicit `unavailable`
    reason instead of being fabricated.
  - Observations are produced by deterministic Rust detectors over existing
    observability reports; fingerprints normalize digits in subject keys for future
    cross-run aggregation.
  - Independent fixtures keep `source/` and `evaluator/` separate; only `source/`
    is copied into a candidate workspace, and execution success is kept distinct
    from independent acceptance.
  - No new external dependencies were added (uses existing blake3/serde/toml/tokio).
- **Consequences**:
  - One physical CAS namespace and one content-id format; existing artifact tests
    and tooling remain compatible.
  - Subsequent phases (Virtual workspace, Graph Overlay, Evolution, Lab) build on
    frozen contracts without reworking storage.
  - Snapshot capture reads the working tree per call; a file watcher/mtime cache and
    git-object/external-pinned storage kinds remain deferred.
  - OS-level isolation for untrusted Lab candidates and NSH Fabric/Evolution/Lab
    screens remain future work.
