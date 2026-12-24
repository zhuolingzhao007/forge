import { expect, test } from "nsh/test";
import { promotionImpact } from "../../src/lib/evolutionPlan";
import {
  EVOLUTION_LEVELS,
  bestComparisonForProposal,
  isCodePatchProposal,
  levelForProposal,
  proposalMatchesLevel,
  targetEffectDescription,
} from "../../src/lib/evolutionLevels";

test("L1-L5 level mapping keeps code_patch in L5 even with runtime_component target_kind", () => {
  expect(EVOLUTION_LEVELS.length).toBe(5);
  const codeProposal = {
    target_kind: "runtime_component",
    proposed_change: { code_patch: { files: [{ path: "crates/a/src/lib.rs", content: "fn main(){}" }] } },
  };
  expect(isCodePatchProposal(codeProposal)).toBe(true);
  expect(levelForProposal(codeProposal)).toBe("L5");
  expect(proposalMatchesLevel(codeProposal, "L5")).toBe(true);
  expect(proposalMatchesLevel(codeProposal, "L4")).toBe(false);

  const toolProposal = { target_kind: "tool", proposed_change: { config: { max_read_chars: 8000 } } };
  expect(levelForProposal(toolProposal)).toBe("L4");
  expect(proposalMatchesLevel(toolProposal, "L4")).toBe(true);
});

test("every target kind has a live consumer and never claims record-only", () => {
  for (const kind of [
    "knowledge",
    "skill",
    "playbook",
    "context_policy",
    "workflow",
    "agent",
    "team",
    "provider",
    "tool",
    "runtime_component",
  ]) {
    const impact = promotionImpact({ target_kind: kind, target_id: "t", proposed_change: { config: {} } });
    expect(impact.live).toBe(true);
    expect(impact.where.includes("接入中")).toBe(false);
    expect(impact.detail.includes("仅记录")).toBe(false);
    expect(targetEffectDescription(kind).length > 4).toBe(true);
  }
  const codeImpact = promotionImpact({ target_kind: "runtime_component", proposed_change: { code_patch: {} } });
  expect(codeImpact.consumer.includes("promote_bundle")).toBe(true);
});

test("bestComparisonForProposal picks the newest experiment with samples and computes pass rates", () => {
  const experiments = [
    { id: "exp-old", proposal_id: "p1", status: "evaluated", baseline_fingerprint: "", evaluator_fingerprint: "", created_at: 10, updated_at: 10 },
    { id: "exp-new", proposal_id: "p1", status: "evaluated", baseline_fingerprint: "", evaluator_fingerprint: "", created_at: 20, updated_at: 20, specification: { kind: "code_contract" } },
    { id: "exp-empty", proposal_id: "p1", status: "running", baseline_fingerprint: "", evaluator_fingerprint: "", created_at: 30, updated_at: 30 },
  ];
  const sampleMap: Record<string, any[]> = {
    "exp-old": [],
    "exp-new": [
      { id: "s1", experiment_id: "exp-new", fixture_id: "f", variant_id: "baseline", repetition: 0, execution_success: true, checks_passed: true, task_success: true, duration_ms: 100, metrics: {} },
      { id: "s2", experiment_id: "exp-new", fixture_id: "f", variant_id: "candidate", repetition: 0, execution_success: true, checks_passed: true, task_success: true, duration_ms: 90, metrics: {} },
      { id: "s3", experiment_id: "exp-new", fixture_id: "f", variant_id: "candidate", repetition: 1, execution_success: false, checks_passed: false, task_success: false, duration_ms: 110, metrics: {} },
    ],
  };
  const view = bestComparisonForProposal("p1", experiments, sampleMap)!;
  expect(view.experimentId).toBe("exp-new");
  expect(view.baseline.passRate).toBe(1);
  expect(view.candidate.runs).toBe(2);
  expect(view.candidate.passed).toBe(1);
  expect(view.candidate.passRate).toBe(0.5);
  expect(view.candidate.avgDurationMs).toBe(100);
  expect(view.kind).toBe("code_contract");

  expect(bestComparisonForProposal("unknown", experiments, sampleMap)).toBe(null);
});
