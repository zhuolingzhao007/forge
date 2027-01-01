import type { OrgEdgeKindValue, OrgLandingInfo, SlotOverridesInput } from "../types/orgTeam";

export type OrgSlotDraft = {
  slotId: string;
  agentId: string;
  parentSlot: string | null;
  responsibility: string;
  required: boolean;
  maxSwarm: number | null;
  overrides?: SlotOverridesInput | null;
};

export type OrgEdgeDraft = { fromSlot: string; toSlot: string; kind: OrgEdgeKindValue };

export type OrgTeamDraft = {
  id: string | null;
  name: string;
  description: string;
  approverTitle: string;
  maxActiveAgents: number;
  allowTemporaryAgents: boolean;
  slots: OrgSlotDraft[];
  edges: OrgEdgeDraft[];
  baseRevision?: number;
  coordination?: string;
  builtin?: boolean;
  landing?: OrgLandingInfo;
  claimGate?: boolean;
};

const EDGE_KINDS: readonly string[] = ["report", "chat", "reviewPr"];

export function canMoveOrgSlot(draft: OrgTeamDraft, slotId: string, newParentSlot: string | null): boolean {
  const parents = new Map(draft.slots.map((s) => [s.slotId, s.parentSlot]));
  if (!parents.has(slotId)) return false;
  if (newParentSlot === null) return true;
  if (!parents.has(newParentSlot) || newParentSlot === slotId) return false;

  const visited = new Set<string>();
  let cursor: string | null = newParentSlot;
  while (cursor !== null && !visited.has(cursor)) {
    if (cursor === slotId) return false;
    visited.add(cursor);
    cursor = parents.get(cursor) ?? null;
  }
  return true;
}

export function moveOrgSlotParent(draft: OrgTeamDraft, slotId: string, newParentSlot: string | null): OrgTeamDraft {
  if (!canMoveOrgSlot(draft, slotId, newParentSlot)) return draft;
  return {
    ...draft,
    slots: draft.slots.map((s) => (s.slotId === slotId ? { ...s, parentSlot: newParentSlot } : s)),
  };
}

export function removeOrgSlot(draft: OrgTeamDraft, slotId: string): OrgTeamDraft {
  const removed = draft.slots.find((s) => s.slotId === slotId);
  if (!removed) return draft;
  const liftedParent = removed.parentSlot;
  return {
    ...draft,
    slots: draft.slots
      .filter((s) => s.slotId !== slotId)
      .map((s) => (s.parentSlot === slotId ? { ...s, parentSlot: liftedParent } : s)),
    edges: draft.edges.filter((e) => e.fromSlot !== slotId && e.toSlot !== slotId),
  };
}

export function validateOrgDraft(draft: OrgTeamDraft): { ok: true } | { ok: false; reason: string } {
  if (!Array.isArray(draft.slots) || draft.slots.length < 1) {
    return { ok: false, reason: "Organization must contain at least one slot." };
  }
  if (typeof draft.name !== "string" || draft.name.trim().length === 0) {
    return { ok: false, reason: "Team name must not be empty." };
  }
  if (!Number.isInteger(draft.maxActiveAgents) || draft.maxActiveAgents < 1) {
    return { ok: false, reason: "Max active agents must be a positive integer." };
  }

  const ids = new Set<string>();
  for (const slot of draft.slots) {
    const id = typeof slot.slotId === "string" ? slot.slotId.trim() : "";
    if (!id) return { ok: false, reason: "Every slot must have a non-empty slotId." };
    if (ids.has(id)) return { ok: false, reason: `Duplicate slotId: ${id}` };
    ids.add(id);
    if (typeof slot.agentId !== "string" || slot.agentId.trim() === "") {
      return { ok: false, reason: `Slot ${id} must be bound to an agent.` };
    }
    if (slot.maxSwarm !== null && !(typeof slot.maxSwarm === "number" && Number.isInteger(slot.maxSwarm) && slot.maxSwarm >= 1)) {
      return { ok: false, reason: `Slot ${id} maxSwarm must be null or a positive integer.` };
    }
  }

  const parents = new Map(draft.slots.map((s) => [s.slotId, s.parentSlot]));
  for (const slot of draft.slots) {
    const parent = slot.parentSlot;
    if (parent !== null) {
      if (!ids.has(parent) || parent === slot.slotId) {
        return { ok: false, reason: `Slot ${slot.slotId} has an invalid parentSlot ${parent}.` };
      }
    }
    const visited = new Set<string>([slot.slotId]);
    let cursor = parent;
    while (cursor !== null) {
      if (visited.has(cursor)) return { ok: false, reason: `Parent cycle detected at ${cursor}.` };
      visited.add(cursor);
      cursor = parents.get(cursor) ?? null;
    }
  }

  for (const edge of draft.edges) {
    if (!ids.has(edge.fromSlot)) {
      return { ok: false, reason: `Edge references unknown fromSlot ${edge.fromSlot}.` };
    }
    if (edge.kind === "land") {
      if (edge.toSlot !== "main") return { ok: false, reason: "Land edges must target main." };
    } else if (EDGE_KINDS.includes(edge.kind)) {
      if (!ids.has(edge.toSlot) || edge.toSlot === edge.fromSlot) {
        return { ok: false, reason: `Edge has invalid toSlot ${edge.toSlot}.` };
      }
    } else {
      return { ok: false, reason: `Unsupported edge kind ${String(edge.kind)}.` };
    }
  }
  return { ok: true };
}
