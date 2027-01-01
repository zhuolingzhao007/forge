import { describe, expect, test } from "nsh/test";
import {
  canMoveOrgSlot,
  moveOrgSlotParent,
  removeOrgSlot,
  validateOrgDraft,
  type OrgSlotDraft,
  type OrgTeamDraft,
} from "../../src/lib/orgDraft";
import { layoutOrgChart, type OrgLayoutInput, type OrgRect } from "../../src/lib/orgChartLayout";

function makeSlot(slotId: string, parentSlot: string | null, overrides: Partial<OrgSlotDraft> = {}): OrgSlotDraft {
  return {
    slotId,
    agentId: "builtin:" + slotId,
    parentSlot,
    responsibility: "Responsibility of " + slotId,
    required: true,
    maxSwarm: 2,
    overrides: null,
    ...overrides,
  };
}

function baseDraft(overrides: Partial<OrgTeamDraft> = {}): OrgTeamDraft {
  return {
    id: "custom:draft-1",
    name: "Engineering Org",
    description: "Valid organization fixture",
    approverTitle: "Lauren",
    maxActiveAgents: 6,
    allowTemporaryAgents: true,
    slots: [
      makeSlot("researcher", null),
      makeSlot("engineering-manager", null),
      makeSlot("backlog", "researcher"),
      makeSlot("research", "researcher"),
      makeSlot("formalizer", "researcher"),
      makeSlot("executor", "engineering-manager"),
      makeSlot("perf-demon", "engineering-manager"),
      makeSlot("lander", "engineering-manager", { maxSwarm: 1 }),
    ],
    edges: [
      { fromSlot: "engineering-manager", toSlot: "researcher", kind: "chat" },
      { fromSlot: "researcher", toSlot: "engineering-manager", kind: "reviewPr" },
      { fromSlot: "lander", toSlot: "main", kind: "land" },
      { fromSlot: "researcher", toSlot: "backlog", kind: "report" },
      { fromSlot: "engineering-manager", toSlot: "executor", kind: "report" },
    ],
    ...overrides,
  };
}

describe("orgDraft pure helpers", () => {
  test("M2-19 canMoveOrgSlot and moveOrgSlotParent enforce cycle safety and immutability", () => {
    // root1 -> childA -> grandA, plus independent root2.
    const draft = baseDraft({
      slots: [
        makeSlot("root1", null),
        makeSlot("childA", "root1"),
        makeSlot("grandA", "childA"),
        makeSlot("root2", null),
      ],
    });
    const snapshot = JSON.stringify(draft);

    // Positive controls: legal moves (another root, root level, current parent).
    expect(canMoveOrgSlot(draft, "childA", "root2")).toBe(true);
    expect(canMoveOrgSlot(draft, "childA", null)).toBe(true);
    expect(canMoveOrgSlot(draft, "childA", "root1")).toBe(true);

    // Negative cases: descendant cycle, self parent, missing slot or parent.
    expect(canMoveOrgSlot(draft, "childA", "grandA")).toBe(false);
    expect(canMoveOrgSlot(draft, "childA", "childA")).toBe(false);
    expect(canMoveOrgSlot(draft, "missing-slot", "root2")).toBe(false);
    expect(canMoveOrgSlot(draft, "childA", "missing-parent")).toBe(false);

    // Valid move: returns a new draft object, updates only target parentSlot, input untouched.
    const moved = moveOrgSlotParent(draft, "childA", "root2");
    expect(moved).not.toBe(draft);
    const movedChild = moved.slots.find((s) => s.slotId === "childA");
    expect(movedChild?.parentSlot).toBe("root2");
    for (const originalSlot of draft.slots) {
      const nextSlot = moved.slots.find((s) => s.slotId === originalSlot.slotId);
      expect(nextSlot).toBeTruthy();
      if (originalSlot.slotId === "childA") {
        expect({ ...nextSlot, parentSlot: originalSlot.parentSlot }).toEqual(originalSlot);
      } else {
        expect(nextSlot).toEqual(originalSlot);
      }
    }
    expect(moved.slots.length).toBe(draft.slots.length);
    expect(JSON.stringify(draft)).toBe(snapshot);

    // Illegal moves: content unchanged and original draft never mutated.
    for (const badParent of ["grandA", "childA", "missing-parent"]) {
      const rejected = moveOrgSlotParent(draft, "childA", badParent);
      expect(rejected).toEqual(JSON.parse(snapshot));
    }
    expect(JSON.stringify(draft)).toBe(snapshot);
  });

  test("M2-20 removeOrgSlot lifts direct children one level, cleans incident edges, preserves input", () => {
    const draft = baseDraft({
      slots: [
        makeSlot("R", null),
        makeSlot("M", "R"),
        makeSlot("C1", "M"),
        makeSlot("C2", "M"),
        makeSlot("G1", "C1"),
        makeSlot("D", null),
      ],
      edges: [
        { fromSlot: "M", toSlot: "R", kind: "report" },
        { fromSlot: "M", toSlot: "C1", kind: "chat" },
        { fromSlot: "R", toSlot: "M", kind: "reviewPr" },
        { fromSlot: "D", toSlot: "R", kind: "chat" },
        { fromSlot: "C1", toSlot: "C2", kind: "reviewPr" },
      ],
    });
    const snapshot = JSON.stringify(draft);

    const next = removeOrgSlot(draft, "M");
    expect(next).not.toBe(draft);
    expect(next.slots.some((s) => s.slotId === "M")).toBe(false);
    expect(next.slots.length).toBe(draft.slots.length - 1);

    // Direct children lifted to removed slot's parent "R"; deeper descendants keep their parents.
    expect(next.slots.find((s) => s.slotId === "C1")?.parentSlot).toBe("R");
    expect(next.slots.find((s) => s.slotId === "C2")?.parentSlot).toBe("R");
    expect(next.slots.find((s) => s.slotId === "G1")?.parentSlot).toBe("C1");

    // Unrelated slots and non-incident edges untouched.
    expect(next.slots.find((s) => s.slotId === "R")).toEqual(draft.slots[0]);
    expect(next.slots.find((s) => s.slotId === "D")).toEqual(draft.slots[5]);
    expect(next.edges).toEqual([
      { fromSlot: "D", toSlot: "R", kind: "chat" },
      { fromSlot: "C1", toSlot: "C2", kind: "reviewPr" },
    ]);
    for (const edge of next.edges) {
      expect(edge.fromSlot).not.toBe("M");
      expect(edge.toSlot).not.toBe("M");
    }

    // Original input not mutated.
    expect(JSON.stringify(draft)).toBe(snapshot);
  });

  test("M2-21 validateOrgDraft accepts valid baseline and rejects each broken field with reason", () => {
    const baseline = baseDraft();
    expect(validateOrgDraft(baseline)).toEqual({ ok: true });

    const cases: { label: string; mutate: () => OrgTeamDraft }[] = [
      {
        label: "whitespace-only name",
        mutate: () => baseDraft({ name: "  " }),
      },
      {
        label: "duplicate slotId without breaking parent references",
        mutate: () => {
          const d = baseDraft();
          const lander = d.slots.find((s) => s.slotId === "lander")!;
          return baseDraft({ slots: [...d.slots, { ...lander }] });
        },
      },
      {
        label: "maxSwarm = 0 on one slot",
        mutate: () => {
          const d = baseDraft();
          return baseDraft({
            slots: d.slots.map((s) => (s.slotId === "executor" ? { ...s, maxSwarm: 0 } : s)),
          });
        },
      },
      {
        label: "maxActiveAgents = 0",
        mutate: () => baseDraft({ maxActiveAgents: 0 }),
      },
      {
        label: "self parent",
        mutate: () => {
          const d = baseDraft();
          return baseDraft({
            slots: d.slots.map((s) => (s.slotId === "backlog" ? { ...s, parentSlot: "backlog" } : s)),
          });
        },
      },
      {
        label: "parent cycle by swapping researcher and backlog parents",
        mutate: () => {
          const d = baseDraft();
          return baseDraft({
            slots: d.slots.map((s) => {
              if (s.slotId === "researcher") return { ...s, parentSlot: "backlog" };
              if (s.slotId === "backlog") return { ...s, parentSlot: "researcher" };
              return s;
            }),
          });
        },
      },
      {
        label: "unknown parentSlot",
        mutate: () => {
          const d = baseDraft();
          return baseDraft({
            slots: d.slots.map((s) => (s.slotId === "executor" ? { ...s, parentSlot: "ghost-slot" } : s)),
          });
        },
      },
      {
        label: "edge with unknown fromSlot",
        mutate: () =>
          baseDraft({
            edges: [...baseDraft().edges, { fromSlot: "ghost-from", toSlot: "researcher", kind: "chat" }],
          }),
      },
      {
        label: "non-land edge with unknown toSlot",
        mutate: () =>
          baseDraft({
            edges: [...baseDraft().edges, { fromSlot: "researcher", toSlot: "ghost-to", kind: "chat" }],
          }),
      },
      {
        label: "land edge with toSlot other than main",
        mutate: () =>
          baseDraft({
            edges: [...baseDraft().edges, { fromSlot: "lander", toSlot: "researcher", kind: "land" }],
          }),
      },
      {
        label: "empty slots array",
        mutate: () => baseDraft({ slots: [], edges: [] }),
      },
    ];

    for (const c of cases) {
      // Control for every negative assertion: unmodified baseline is still accepted.
      expect(validateOrgDraft(baseline).ok).toBe(true);
      const broken = c.mutate();
      const result = validateOrgDraft(broken);
      if (result.ok) {
        throw new Error("Expected validateOrgDraft to reject " + c.label + ", but got ok:true");
      }
      expect(result.ok).toBe(false);
      expect(typeof result.reason).toBe("string");
      expect(result.reason.length > 0).toBe(true);
    }

    expect(validateOrgDraft(baseline).ok).toBe(true);
  });
});

function assertValidOrgLayout(input: OrgLayoutInput, opts?: { cardW?: number; cardH?: number; hGap?: number; vGap?: number }) {
  const result = layoutOrgChart(input, opts);

  expect(result.width > 0).toBe(true);
  expect(result.height > 0).toBe(true);
  expect(result.approverBox.w > 0).toBe(true);
  expect(result.approverBox.h > 0).toBe(true);

  const slotBoxes: { slotId: string; rect: OrgRect }[] = [];
  for (const slot of input.slots) {
    const box = result.boxes[slot.slotId];
    expect(box).toBeTruthy();
    if (!box) throw new Error("Missing layout box for " + slot.slotId);
    expect(box.w > 0).toBe(true);
    expect(box.h > 0).toBe(true);
    expect(box.x >= 0 && box.y >= 0).toBe(true);
    expect(box.x + box.w <= result.width + 0.01).toBe(true);
    expect(box.y + box.h <= result.height + 0.01).toBe(true);
    slotBoxes.push({ slotId: slot.slotId, rect: box });
  }

  // Approver box also inside canvas bounds.
  expect(result.approverBox.x >= 0 && result.approverBox.y >= 0).toBe(true);
  expect(result.approverBox.x + result.approverBox.w <= result.width + 0.01).toBe(true);
  expect(result.approverBox.y + result.approverBox.h <= result.height + 0.01).toBe(true);

  // Pairwise non-overlap of every slot box and against approverBox.
  const allRects = [...slotBoxes.map((s) => s.rect), result.approverBox];
  for (let i = 0; i < slotBoxes.length; i++) {
    for (let j = i + 1; j < allRects.length; j++) {
      const a = allRects[i]!;
      const b = allRects[j]!;
      expect(a.x < b.x + b.w - 0.01 && b.x < a.x + a.w - 0.01 && a.y < b.y + b.h - 0.01 && b.y < a.y + a.h - 0.01).toBe(false);
    }
  }

  // Approver sits above all root slots (its bottom edge at or above root tops).
  const roots = input.slots.filter((s) => !s.parentSlot);
  expect(roots.length > 0).toBe(true);
  const minRootY = Math.min(...roots.map((s) => result.boxes[s.slotId]!.y));
  expect(result.approverBox.y + result.approverBox.h <= minRootY + 0.01).toBe(true);

  // Every non-null parentSlot has a matching directed edge with orthogonal polyline.
  for (const edge of result.edges) {
    expect(edge.points.length >= 2).toBe(true);
    for (let i = 1; i < edge.points.length; i++) {
      const p1 = edge.points[i - 1]!;
      const p2 = edge.points[i]!;
      expect(p1.x === p2.x || p1.y === p2.y).toBe(true);
    }
  }

  // Parent horizontally centered within its children's horizontal envelope.
  for (const parent of input.slots) {
    const children = input.slots.filter((s) => s.parentSlot === parent.slotId);
    if (children.length === 0) continue;
    const parentBox = result.boxes[parent.slotId]!;
    const childCenters = children.map((c) => {
      const cb = result.boxes[c.slotId]!;
      return cb.x + cb.w / 2;
    });
    const minCenter = Math.min(...childCenters);
    const maxCenter = Math.max(...childCenters);
    const parentCenter = parentBox.x + parentBox.w / 2;
    expect(parentCenter >= minCenter - 0.5).toBe(true);
    expect(parentCenter <= maxCenter + 0.5).toBe(true);

    for (const child of children) {
      const matching = result.edges.find((e) => e.from === parent.slotId && e.to === child.slotId);
      expect(matching).toBeTruthy();
      if (!matching) throw new Error(`Missing edge ${parent.slotId} -> ${child.slotId}`);
      expect(matching.points.length >= 2).toBe(true);
    }
  }
}

describe("layoutOrgChart pure layout", () => {
  test("M2-22 builtin 8-slot org chart has non-overlapping boxes, approver on top, orthogonal edges", () => {
    const input: OrgLayoutInput = {
      approverTitle: "Lauren",
      slots: [
        { slotId: "researcher", parentSlot: null },
        { slotId: "engineering-manager", parentSlot: null },
        { slotId: "backlog", parentSlot: "researcher" },
        { slotId: "research", parentSlot: "researcher" },
        { slotId: "formalizer", parentSlot: "researcher" },
        { slotId: "executor", parentSlot: "engineering-manager" },
        { slotId: "perf-demon", parentSlot: "engineering-manager" },
        { slotId: "lander", parentSlot: "engineering-manager" },
      ],
    };
    assertValidOrgLayout(input);
    expect(Object.keys(layoutOrgChart(input).boxes).length).toBeGreaterThanOrEqual(8);
  });

  test("M2-22 wider custom 10-slot tree stays non-overlapping with default and custom gaps", () => {
    const input: OrgLayoutInput = {
      approverTitle: "Approver",
      slots: [
        { slotId: "root-a", parentSlot: null },
        { slotId: "root-b", parentSlot: null },
        { slotId: "root-c", parentSlot: null },
        { slotId: "a1", parentSlot: "root-a" },
        { slotId: "a2", parentSlot: "root-a" },
        { slotId: "a3", parentSlot: "root-a" },
        { slotId: "a4", parentSlot: "root-a" },
        { slotId: "a5", parentSlot: "root-a" },
        { slotId: "b1", parentSlot: "root-b" },
        { slotId: "c1", parentSlot: "root-c" },
      ],
    };
    assertValidOrgLayout(input);
    assertValidOrgLayout(input, { cardW: 200, cardH: 90, hGap: 40, vGap: 70 });
  });
});
