import { Canvas, Text, View, token } from "nsh";
import type { CodeMapLayout } from "../../lib/codeMapLayout";
import { t } from "../../i18n";

function LegendSwatch(props: { kind: "solid" | "dashed" | "accent" }) {
  if (props.kind === "dashed") {
    return (
      <View class="flex-row items-center" style={{ gap: 2 }}>
        <View style={{ width: 4, height: 2, backgroundColor: token("muted-foreground") }} />
        <View style={{ width: 4, height: 2, backgroundColor: token("muted-foreground") }} />
        <View style={{ width: 4, height: 2, backgroundColor: token("muted-foreground") }} />
      </View>
    );
  }
  return (
    <View
      style={{
        width: 18,
        height: props.kind === "accent" ? 3 : 2,
        backgroundColor: props.kind === "accent" ? token("accent") : token("muted-foreground"),
      }}
    />
  );
}

/** Legend explaining edge styles and highlight color on the map. */
export function CodeMapLegend(props: { unresolvedImports: number }) {
  return (
    <View
      class="flex-row items-center gap-4 border-b border-border bg-surface px-4 py-1.5"
      style={{ flexShrink: 0 }}
    >
      <View class="flex-row items-center gap-1.5">
        <LegendSwatch kind="solid" />
        <Text class="text-[11px] text-muted-foreground">{t("graph.mapLegendImport")}</Text>
      </View>
      <View class="flex-row items-center gap-1.5">
        <LegendSwatch kind="dashed" />
        <Text class="text-[11px] text-muted-foreground">{t("graph.mapLegendBridge")}</Text>
      </View>
      <View class="flex-row items-center gap-1.5">
        <LegendSwatch kind="accent" />
        <Text class="text-[11px] text-muted-foreground">{t("graph.mapLegendSelected")}</Text>
      </View>
      <View style={{ flex: 1 }} />
      <If when={props.unresolvedImports > 0}>
        <Text class="text-[10.5px] text-faint">
          {t("graph.mapUnresolvedCount", { n: props.unresolvedImports })}
        </Text>
      </If>
    </View>
  );
}

/** Decorative Canvas layer drawing orthogonal dependency edges and arrowheads between cards. */
export function CodeMapEdgesCanvas(props: {
  layout: CodeMapLayout;
  selectedId: string | null;
}) {
  return (
    <Canvas
      style={{
        position: "absolute",
        left: 0,
        top: 0,
        width: props.layout.width,
        height: props.layout.height,
      }}
      accessibilityElementsHidden={true}
      draw={(cx) => {
        for (const route of props.layout.routes) {
          const related = !props.selectedId || route.from === props.selectedId || route.to === props.selectedId;
          const highlighted = !!props.selectedId && related;
          const color = highlighted ? token("accent") : token("muted-foreground");
          cx.save();
          cx.globalAlpha = !props.selectedId ? 0.55 : related ? 0.95 : 0.12;
          cx.strokeStyle = color;
          cx.fillStyle = color;
          cx.lineWidth = highlighted ? 2 : 1.25;
          cx.setLineDash(route.kind === "bridge" ? [5, 4] : []);
          const pts = route.points;
          if (pts.length >= 2) {
            cx.beginPath();
            cx.moveTo(pts[0].x, pts[0].y);
            for (let i = 1; i < pts.length; i += 1) cx.lineTo(pts[i].x, pts[i].y);
            cx.stroke();

            const end = pts[pts.length - 1];
            let prev = pts[0];
            for (let j = pts.length - 2; j >= 0; j -= 1) {
              if (pts[j].x !== end.x || pts[j].y !== end.y) {
                prev = pts[j];
                break;
              }
            }
            const dx = end.x - prev.x;
            const dy = end.y - prev.y;
            const len = Math.hypot(dx, dy);
            if (len > 0) {
              const ux = dx / len;
              const uy = dy / len;
              const bx = end.x - ux * 10;
              const by = end.y - uy * 10;
              const px = -uy * 4;
              const py = ux * 4;
              cx.setLineDash([]);
              cx.beginPath();
              cx.moveTo(end.x, end.y);
              cx.lineTo(bx + px, by + py);
              cx.lineTo(bx - px, by - py);
              cx.closePath();
              cx.fill();
            }
          }
          cx.restore();
        }
      }}
    />
  );
}
