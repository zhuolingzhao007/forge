export type OrgLayoutInput = {
  slots: { slotId: string; parentSlot: string | null }[];
  approverTitle?: string | null;
};

export type OrgRect = { x: number; y: number; w: number; h: number };

export type OrgLayoutResult = {
  width: number;
  height: number;
  boxes: Record<string, OrgRect>;
  approverBox: OrgRect;
  edges: { from: string; to: string; points: { x: number; y: number }[] }[];
};

type Placed = { x: number; y: number; left: number; right: number };

/** Tidy tree layout: leaves occupy ordered slots and parents center over their child envelope. */
export function layoutOrgChart(
  input: OrgLayoutInput,
  opts?: { cardW?: number; cardH?: number; hGap?: number; vGap?: number },
): OrgLayoutResult {
  const cardW = opts?.cardW ?? 200;
  const cardH = opts?.cardH ?? 76;
  const hGap = opts?.hGap ?? 28;
  const vGap = opts?.vGap ?? 56;
  const marginX = 24;
  const marginY = 16;
  const step = cardW + hGap;

  const byId = new Map<string, { slotId: string; parentSlot: string | null }>();
  for (const slot of input.slots) {
    if (!byId.has(slot.slotId)) byId.set(slot.slotId, slot);
  }

  const children = new Map<string, string[]>();
  const roots: string[] = [];
  for (const slot of byId.values()) {
    if (slot.parentSlot && byId.has(slot.parentSlot) && slot.parentSlot !== slot.slotId) {
      const list = children.get(slot.parentSlot) ?? [];
      list.push(slot.slotId);
      children.set(slot.parentSlot, list);
    } else {
      roots.push(slot.slotId);
    }
  }

  const placed = new Map<string, Placed>();
  let leafCursor = 0;

  const place = (slotId: string, depth: number, ancestors: Set<string>): void => {
    if (placed.has(slotId)) return;
    if (ancestors.has(slotId)) return;
    ancestors.add(slotId);

    const kids = children.get(slotId) ?? [];
    for (const kid of kids) {
      if (!ancestors.has(kid)) place(kid, depth + 1, ancestors);
    }
    const childNodes = kids.map((id) => placed.get(id)).filter((p): p is Placed => p !== undefined);
    const y = marginY + cardH + vGap + depth * (cardH + vGap);
    if (childNodes.length === 0) {
      const index = leafCursor++;
      placed.set(slotId, { x: marginX + index * step, y, left: index, right: index });
    } else {
      const minChildX = Math.min(...childNodes.map((c) => c.x));
      const maxChildX = Math.max(...childNodes.map((c) => c.x));
      const left = Math.min(...childNodes.map((c) => c.left));
      const right = Math.max(...childNodes.map((c) => c.right));
      placed.set(slotId, { x: (minChildX + maxChildX) / 2, y, left, right });
    }
    ancestors.delete(slotId);
  };

  for (const rootId of roots) place(rootId, 0, new Set());

  // Defensive fallback for disconnected cyclic remnants so every slot still gets a box.
  let extraRow = 0;
  for (const id of byId.keys()) {
    if (placed.has(id)) continue;
    placed.set(id, { x: marginX + leafCursor * step, y: marginY + (extraRow + 2) * (cardH + vGap), left: leafCursor, right: leafCursor });
    leafCursor += 1;
    extraRow += 1;
  }

  const rootBoxes = roots.map((id) => placed.get(id)!).filter(Boolean);
  const minRootCenter = rootBoxes.length ? Math.min(...rootBoxes.map((b) => b.x + cardW / 2)) : marginX + cardW / 2;
  const maxRootCenter = rootBoxes.length ? Math.max(...rootBoxes.map((b) => b.x + cardW / 2)) : minRootCenter;
  const approverBox: OrgRect = { x: (minRootCenter + maxRootCenter) / 2 - cardW / 2, y: marginY, w: cardW, h: cardH };

  const boxes: Record<string, OrgRect> = {};
  for (const [id, pos] of placed) boxes[id] = { x: pos.x, y: pos.y, w: cardW, h: cardH };

  const allRects = [...Object.values(boxes), approverBox];
  const width = Math.max(...allRects.map((r) => r.x + r.w)) + marginX;
  const height = Math.max(...allRects.map((r) => r.y + r.h)) + marginY;

  const edges: OrgLayoutResult["edges"] = [];
  for (const slot of byId.values()) {
    const parentId = slot.parentSlot;
    if (!parentId || !boxes[parentId] || !boxes[slot.slotId]) continue;
    const pb = boxes[parentId]!;
    const cb = boxes[slot.slotId]!;
    const px = pb.x + cardW / 2;
    const cx = cb.x + cardW / 2;
    const topY = pb.y + cardH;
    const midY = (topY + cb.y) / 2;
    edges.push({
      from: parentId,
      to: slot.slotId,
      points: [
        { x: px, y: topY },
        { x: px, y: midY },
        { x: cx, y: midY },
        { x: cx, y: cb.y },
      ],
    });
  }

  return { width, height, boxes, approverBox, edges };
}
