import { Text, View } from "nsh";
import { t } from "../../i18n";
import { agentDomId } from "../../lib/agentLanes";
import { layoutOrgChart, type OrgLayoutResult, type OrgRect } from "../../lib/orgChartLayout";
import type { OrgSlotDraft } from "../../lib/orgDraft";
import type { AppState } from "../../store";
import { COLOR_MOTION_CLASS } from "../../ui/motion";

type Segment = { key: string; x: number; y: number; w: number; h: number };

function connectorSegments(edges: OrgLayoutResult["edges"]): Segment[] {
  const segments: Segment[] = [];
  edges.forEach((edge, edgeIndex) => {
    for (let i = 1; i < edge.points.length; i++) {
      const a = edge.points[i - 1]!;
      const b = edge.points[i]!;
      if (a.x === b.x && a.y === b.y) continue;
      if (a.x === b.x) {
        segments.push({ key: `${edgeIndex}-${i}v`, x: a.x - 1, y: Math.min(a.y, b.y), w: 2, h: Math.abs(b.y - a.y) });
      } else if (a.y === b.y) {
        segments.push({ key: `${edgeIndex}-${i}h`, x: Math.min(a.x, b.x), y: a.y - 1, w: Math.abs(b.x - a.x), h: 2 });
      }
    }
  });
  return segments;
}

/** Read-only reactive tree canvas bound to the current organization draft. */
export function OrgChartCanvas(props: { state: AppState }) {
  const s = props.state;

  const layout = () => {
    const draft = s.orgDraft();
    return layoutOrgChart(
      {
        approverTitle: draft?.approverTitle ?? "",
        slots: (draft?.slots ?? []).map((slot) => ({ slotId: slot.slotId, parentSlot: slot.parentSlot })),
      },
      { cardW: 100, cardH: 56, hGap: 10, vGap: 32 },
    );
  };

  const agentLabel = (slot: OrgSlotDraft): string => {
    const preset = s.agents().find((a) => a.id === slot.agentId);
    if (preset) return preset.name;
    const info = s.orgTeamDetail()?.slots.find((item) => item.agentId === slot.agentId || item.slotId === slot.slotId);
    return info?.agentName ?? slot.agentId;
  };

  const boxStyle = (rect: OrgRect) => ({
    position: "absolute" as const,
    left: rect.x,
    top: rect.y,
    width: rect.w,
    height: rect.h,
  });

  return (
    <View class="flex-1 flex-col min-w-0 bg-background" style={{ minHeight: 0 }}>
      <If when={s.orgDraft() !== null} else={<EmptyCanvas />}>
        <View class="flex-1 p-3" style={{ minHeight: 0 }}>
          <View
            class="rounded-[10px] border border-border bg-surface"
            style={{ position: "relative", width: layout().width, height: layout().height }}
          >
            <Each of={connectorSegments(layout().edges)} key={(seg) => seg.key}>
              {(seg) => (
                <View
                  class="bg-border"
                  style={{ position: "absolute", left: seg().x, top: seg().y, width: seg().w, height: seg().h, pointerEvents: "none" }}
                />
              )}
            </Each>

            <View
              testID="org-approver-node"
              class="flex-col items-center justify-center rounded-[8px] border border-border-strong bg-surface-2 px-1"
              style={boxStyle(layout().approverBox)}
            >
              <Text class="text-[11.5px] text-foreground font-semibold truncate" style={{ maxWidth: "92%" }}>
                {s.orgDraft()?.approverTitle || t("orgTeam.defaultApprover")}
              </Text>
              <Text class="text-[10px] text-muted-foreground truncate" style={{ maxWidth: "92%" }}>
                {t("orgTeam.approverLabel")}
              </Text>
            </View>

            <Each of={s.orgDraft()?.slots ?? []} key={(slot) => slot.slotId}>
              {(slot) => (
                <View
                  role="button"
                  testID={"org-slot-node-" + agentDomId(slot().slotId)}
                  accessibilityLabel={agentLabel(slot())}
                  onPress={() => s.selectOrgSlot(slot().slotId)}
                  class={
                    "flex-col items-center justify-center rounded-[8px] border px-1 " + COLOR_MOTION_CLASS + " " +
                    (s.selectedOrgSlotId() === slot().slotId
                      ? "border-accent bg-accent-weak"
                      : "border-border bg-surface hover:border-border-strong")
                  }
                  style={boxStyle(layout().boxes[slot().slotId] ?? { x: 0, y: 0, w: 100, h: 56 })}
                >
                  <Text
                    class={
                      "text-[11px] truncate text-center " +
                      (s.selectedOrgSlotId() === slot().slotId ? "text-accent font-semibold" : "text-foreground")
                    }
                    style={{ maxWidth: "94%" }}
                  >
                    {agentLabel(slot())}
                  </Text>
                </View>
              )}
            </Each>
          </View>
        </View>
      </If>
    </View>
  );
}

function EmptyCanvas() {
  return (
    <View testID="team-org-empty" class="flex-1 items-center justify-center p-6">
      <Text class="text-xs text-muted-foreground">{t("orgTeam.emptyDraft")}</Text>
    </View>
  );
}
