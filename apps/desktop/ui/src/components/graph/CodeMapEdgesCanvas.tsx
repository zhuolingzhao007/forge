import { Canvas, Text, View, token } from "nsh";
import { SvgIcon } from "ui-native";
import type { CodeMapDirection, CodeMapLayerBand, CodeMapLayout, CodeMapRoute } from "../../lib/codeMapLayout";
import {
  alphaHex,
  arrowFillColor,
  laneBorder,
  laneDivider,
  laneFill,
  laneHeaderFill,
  lineColor,
  type CodeMapBaseColors,
} from "../../lib/codeMapPalette";
import { t } from "../../i18n";
import { Btn } from "../../ui/primitives";

const chevronSvg = (d: string) =>
  `<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="${d}"/></svg>`;
const LEFT_CHEVRON_SVG = chevronSvg("m15 18-6-6 6-6");
const RIGHT_CHEVRON_SVG = chevronSvg("m9 18 6-6-6-6");
const UP_CHEVRON_SVG = chevronSvg("m18 15-6-6-6 6");
const DOWN_CHEVRON_SVG = chevronSvg("m6 9 6 6 6-6");
const MINUS_SVG = chevronSvg("M5 12h14");
const PLUS_SVG = chevronSvg("M12 5v14M5 12h14");

type Pt = { x: number; y: number };
type DrawCtx = Parameters<NonNullable<Parameters<typeof Canvas>[0]["draw"]>>[0];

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

/** Legend explaining edge styles, direction switch and 2D pan controls. */
export function CodeMapLegend(props: {
  unresolvedImports: number;
  direction: CodeMapDirection;
  zoom: number;
  onToggleDirection: () => void;
  onPanX: (deltaX: number) => void;
  onPanY: (deltaY: number) => void;
  onReset: () => void;
  onZoomIn: () => void;
  onZoomOut: () => void;
  onZoomReset: () => void;
  onFitWidth: () => void;
}) {
  return (
    <View
      class="flex-row flex-wrap items-center gap-3 border-b border-border bg-surface px-4 py-1.5"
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
      <Btn variant="pill" onPress={props.onToggleDirection} testID="code-map-toggle-direction">
        <Text class="text-[11px] text-foreground">
          {props.direction === "rows" ? t("graph.mapDirRows") : t("graph.mapDirCols")}
        </Text>
      </Btn>
      <View style={{ flex: 1 }} />
      <Text class="text-[10.5px] text-faint">{t("graph.mapPanHint")}</Text>
      <If when={props.unresolvedImports > 0}>
        <Text class="text-[10.5px] text-faint">
          {t("graph.mapUnresolvedCount", { n: props.unresolvedImports })}
        </Text>
      </If>
      <View class="flex-row items-center gap-1">
        <Btn variant="icon-sm" onPress={props.onZoomOut} accessibilityLabel={t("graph.mapZoomOut")} testID="code-map-zoom-out">
          <SvgIcon markup={MINUS_SVG} size={14} />
        </Btn>
        <Btn variant="pill" onPress={props.onZoomReset} accessibilityLabel={t("graph.mapZoomReset")} testID="code-map-zoom-reset">
          <Text class="text-[11px] text-foreground">{`${Math.round(props.zoom * 100)}%`}</Text>
        </Btn>
        <Btn variant="icon-sm" onPress={props.onZoomIn} accessibilityLabel={t("graph.mapZoomIn")} testID="code-map-zoom-in">
          <SvgIcon markup={PLUS_SVG} size={14} />
        </Btn>
        <Btn variant="pill" onPress={props.onFitWidth} accessibilityLabel={t("graph.mapFitWidth")} testID="code-map-fit-width">
          <Text class="text-[11px] text-foreground">{t("graph.mapFitWidth")}</Text>
        </Btn>
      </View>
      <View class="flex-row items-center gap-1">
        <Btn variant="icon-sm" onPress={() => props.onPanY(-240)} accessibilityLabel={t("graph.mapPanUp")} testID="code-map-pan-up">
          <SvgIcon markup={UP_CHEVRON_SVG} size={14} />
        </Btn>
        <Btn variant="icon-sm" onPress={() => props.onPanY(240)} accessibilityLabel={t("graph.mapPanDown")} testID="code-map-pan-down">
          <SvgIcon markup={DOWN_CHEVRON_SVG} size={14} />
        </Btn>
        <Btn variant="icon-sm" onPress={() => props.onPanX(-360)} accessibilityLabel={t("graph.mapPanLeft")} testID="code-map-pan-left">
          <SvgIcon markup={LEFT_CHEVRON_SVG} size={14} />
        </Btn>
        <Btn variant="icon-sm" onPress={() => props.onPanX(360)} accessibilityLabel={t("graph.mapPanRight")} testID="code-map-pan-right">
          <SvgIcon markup={RIGHT_CHEVRON_SVG} size={14} />
        </Btn>
        <Btn variant="pill" onPress={props.onReset} accessibilityLabel={t("graph.mapPanReset")} testID="code-map-pan-reset">
          <Text class="text-[11px] text-foreground">{t("graph.mapPanReset")}</Text>
        </Btn>
      </View>
    </View>
  );
}

function roundedRectPath(cx: DrawCtx, x: number, y: number, w: number, h: number, r: number) {
  const rad = Math.max(0, Math.min(r, w / 2, h / 2));
  cx.beginPath();
  cx.moveTo(x + rad, y);
  cx.lineTo(x + w - rad, y);
  cx.quadraticCurveTo(x + w, y, x + w, y + rad);
  cx.lineTo(x + w, y + h - rad);
  cx.quadraticCurveTo(x + w, y + h, x + w - rad, y + h);
  cx.lineTo(x + rad, y + h);
  cx.quadraticCurveTo(x, y + h, x, y + h - rad);
  cx.lineTo(x, y + rad);
  cx.quadraticCurveTo(x, y, x + rad, y);
  cx.closePath();
}

/** Smooth rounded-corner orthogonal trace; radius never exceeds half of adjacent segments. */
function traceSmoothPolyline(cx: DrawCtx, pts: Pt[], maxRadius: number) {
  if (pts.length === 0) return;
  cx.beginPath();
  cx.moveTo(pts[0].x, pts[0].y);
  if (pts.length === 1) return;
  for (let i = 1; i < pts.length - 1; i++) {
    const prev = pts[i - 1];
    const curr = pts[i];
    const next = pts[i + 1];
    const l1 = Math.hypot(curr.x - prev.x, curr.y - prev.y);
    const l2 = Math.hypot(next.x - curr.x, next.y - curr.y);
    const r = Math.min(maxRadius, l1 / 2, l2 / 2);
    if (l1 === 0 || l2 === 0 || r < 0.5) {
      cx.lineTo(curr.x, curr.y);
      continue;
    }
    const aX = curr.x - ((curr.x - prev.x) / l1) * r;
    const aY = curr.y - ((curr.y - prev.y) / l1) * r;
    const bX = curr.x + ((next.x - curr.x) / l2) * r;
    const bY = curr.y + ((next.y - curr.y) / l2) * r;
    cx.lineTo(aX, aY);
    cx.quadraticCurveTo(curr.x, curr.y, bX, bY);
  }
  const last = pts[pts.length - 1];
  cx.lineTo(last.x, last.y);
}

/** Arc-length midpoint on longest interior corridor segment for clean label placement. */
function corridorMidpoint(pts: Pt[]): Pt {
  let bestLen = -1;
  let bestMid: Pt = pts[Math.floor(pts.length / 2)] || { x: 0, y: 0 };
  for (let i = 1; i < pts.length; i++) {
    const len = Math.hypot(pts[i].x - pts[i - 1].x, pts[i].y - pts[i - 1].y);
    if (len > bestLen) {
      bestLen = len;
      bestMid = {
        x: (pts[i].x + pts[i - 1].x) / 2,
        y: (pts[i].y + pts[i - 1].y) / 2,
      };
    }
  }
  return bestMid;
}

/** Filled + thin-stroked dart arrowhead (beautiful-mermaid refX inset technique). */
function drawArrowHead(
  cx: DrawCtx,
  pts: Pt[],
  color: string,
  highlighted: boolean,
  alpha: number,
) {
  const end = pts[pts.length - 1];
  let prev = pts[0];
  for (let j = pts.length - 2; j >= 0; j--) {
    if (pts[j].x !== end.x || pts[j].y !== end.y) {
      prev = pts[j];
      break;
    }
  }
  const dx = end.x - prev.x;
  const dy = end.y - prev.y;
  const len = Math.hypot(dx, dy);
  if (len < 1) return;
  const ux = dx / len;
  const uy = dy / len;
  const nx = -uy;
  const ny = ux;
  const tipX = end.x - ux * 2.5;
  const tipY = end.y - uy * 2.5;
  const bodyLen = highlighted ? 9.5 : 8.5;
  const halfW = highlighted ? 3.9 : 3.5;
  const baseX = tipX - ux * bodyLen;
  const baseY = tipY - uy * bodyLen;

  cx.save();
  cx.setLineDash([]);
  cx.globalAlpha = alpha;
  cx.fillStyle = color;
  cx.strokeStyle = color;
  cx.lineWidth = 0.75;
  cx.lineJoin = "round";
  cx.beginPath();
  cx.moveTo(tipX, tipY);
  cx.lineTo(baseX + nx * halfW, baseY + ny * halfW);
  cx.lineTo(baseX - nx * halfW, baseY - ny * halfW);
  cx.closePath();
  cx.fill();
  cx.stroke();
  cx.restore();
}

function drawLaneBand(cx: DrawCtx, band: CodeMapLayerBand, colors: CodeMapBaseColors) {
  cx.save();
  roundedRectPath(cx, band.x, band.y, band.w, band.h, 14);
  cx.fillStyle = laneFill(colors, band.layer);
  cx.globalAlpha = 1;
  cx.fill();

  cx.save();
  roundedRectPath(cx, band.x, band.y, band.w, band.h, 14);
  cx.clip();
  cx.fillStyle = laneHeaderFill(colors, band.layer);
  cx.fillRect(band.x, band.y, band.w, band.headerH);
  cx.restore();

  cx.beginPath();
  cx.moveTo(band.x, band.y + band.headerH);
  cx.lineTo(band.x + band.w, band.y + band.headerH);
  cx.strokeStyle = laneDivider(colors);
  cx.lineWidth = 1;
  cx.stroke();

  roundedRectPath(cx, band.x, band.y, band.w, band.h, 14);
  cx.strokeStyle = laneBorder(colors);
  cx.lineWidth = 1;
  cx.stroke();
  cx.restore();
}

function drawRouteStroke(
  cx: DrawCtx,
  route: CodeMapRoute,
  colors: CodeMapBaseColors,
  highlighted: boolean,
  dimmed: boolean,
) {
  if (route.points.length < 2) return;
  cx.save();
  cx.lineCap = "round";
  cx.lineJoin = "round";

  if (highlighted) {
    traceSmoothPolyline(cx, route.points, 11);
    cx.setLineDash([]);
    cx.strokeStyle = alphaHex(colors.accent, 0.14);
    cx.lineWidth = 5.5;
    cx.globalAlpha = 1;
    cx.stroke();
  }

  traceSmoothPolyline(cx, route.points, 11);
  cx.strokeStyle = lineColor(colors, route.kind, highlighted);
  cx.lineWidth = highlighted ? 1.8 : route.kind === "bridge" ? 1.25 : 1.35;
  cx.globalAlpha = dimmed ? 0.16 : highlighted ? 0.95 : 0.85;
  cx.setLineDash(route.kind === "bridge" ? [4, 4] : []);
  cx.stroke();
  cx.restore();

  drawArrowHead(
    cx,
    route.points,
    arrowFillColor(colors, route.kind, highlighted),
    highlighted,
    dimmed ? 0.2 : 0.92,
  );
}

function drawWeightPill(cx: DrawCtx, route: CodeMapRoute, weight: number, colors: CodeMapBaseColors, highlighted: boolean) {
  const mid = corridorMidpoint(route.points);
  const label = String(weight);
  cx.save();
  cx.font = "600 10px -apple-system, BlinkMacSystemFont, sans-serif";
  cx.textAlign = "center";
  cx.textBaseline = "middle";
  const textW = cx.measureText(label).width;
  const w = Math.max(20, textW + 12);
  const h = 17;
  roundedRectPath(cx, mid.x - w / 2, mid.y - h / 2, w, h, 8.5);
  cx.fillStyle = colors.card;
  cx.globalAlpha = 1;
  cx.fill();
  cx.strokeStyle = highlighted ? colors.accent : laneBorder(colors);
  cx.lineWidth = highlighted ? 1.2 : 0.9;
  cx.stroke();
  cx.fillStyle = highlighted ? colors.accent : colors.mutedForeground;
  cx.fillText(label, mid.x, mid.y + 0.5);
  cx.restore();
}

/**
 * Decorative vector layer drawn back-to-front (beautiful-mermaid order):
 * lane bands & header bands → non-highlighted edges → highlighted edges → weight pills.
 * Native cards and lane header pills render above this canvas.
 */
export function CodeMapEdgesCanvas(props: {
  layout: CodeMapLayout;
  selectedId: string | null;
  colors: CodeMapBaseColors;
  weights: Record<string, number>;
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
        const colors = props.colors;
        const selectedId = props.selectedId;

        for (const band of props.layout.bands) {
          drawLaneBand(cx, band, colors);
        }

        for (const route of props.layout.routes) {
          const highlighted = !!selectedId && (route.from === selectedId || route.to === selectedId);
          if (!highlighted) {
            drawRouteStroke(cx, route, colors, false, !!selectedId);
          }
        }
        if (selectedId) {
          for (const route of props.layout.routes) {
            if (route.from === selectedId || route.to === selectedId) {
              drawRouteStroke(cx, route, colors, true, false);
            }
          }
        }

        for (const route of props.layout.routes) {
          const highlighted = !!selectedId && (route.from === selectedId || route.to === selectedId);
          if (selectedId && !highlighted) continue;
          const w = props.weights[route.edgeKey] ?? 0;
          if (w > 1) drawWeightPill(cx, route, w, colors, highlighted);
        }
      }}
    />
  );
}
