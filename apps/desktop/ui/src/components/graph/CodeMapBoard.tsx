import { Text, View, computed, effect, signal, token } from "nsh";
import { Icon } from "ui-native";
import type { CodeMapNode, CodeMapResponse } from "../../api/generated";
import {
  computeCodeMapLayout,
  headerPillBox,
  type CodeMapDirection,
} from "../../lib/codeMapLayout";
import { adjacentMapNodeIds } from "../../lib/codeMapModel";
import {
  clampMapZoom,
  mapViewportOrigin,
  zoomMapAround,
} from "../../lib/codeMapViewport";
import {
  laneDivider,
  laneHeaderFill,
  layerAccentColor,
  type CodeMapBaseColors,
} from "../../lib/codeMapPalette";
import { t } from "../../i18n";
import { CodeMapNodeCard } from "./CodeMapCard";
import { CodeMapEdgesCanvas, CodeMapLegend } from "./CodeMapEdgesCanvas";

/**
 * Board surface: one clipped viewport with explicit 2D pan + vector zoom (`scale` with top-left
 * origin and `left/top` placement). Plain wheel/two-finger scroll pans; Ctrl/Cmd+wheel or trackpad
 * pinch zooms around the cursor; content smaller than the viewport stays centered on that axis.
 */
export function CodeMapBoard(props: {
  map: CodeMapResponse | null;
  busy: boolean;
  hasProject: boolean;
  selectedId: string | null;
  focusRequest: { id: string; seq: number } | null;
  summaryFor: (node: CodeMapNode) => string;
  onSelect: (id: string) => void;
  onDrill: (path: string) => void;
}) {
  const direction = signal<CodeMapDirection>("rows");
  const viewW = signal(1000);
  const viewH = signal(800);
  const panX = signal(0);
  const panY = signal(0);
  const zoom = signal(1);

  const colors = computed<CodeMapBaseColors>(() => ({
    background: token("background"),
    card: token("card"),
    foreground: token("foreground"),
    mutedForeground: token("muted-foreground"),
    border: token("border"),
    accent: token("accent"),
    series: [token("chart-1"), token("chart-2"), token("chart-3"), token("chart-4"), token("chart-5")],
  }));

  const weights = computed(() => {
    const out: Record<string, number> = {};
    for (const e of props.map?.edges || []) out[`${e.from}->${e.to}:${e.kind}`] = e.weight;
    return out;
  });

  const layout = computed(() =>
    computeCodeMapLayout(
      props.map ?? { nodes: [], edges: [] },
      direction() === "rows"
        ? { direction: "rows", availableWidth: viewW() }
        : { direction: "columns", availableWidth: viewW(), rowGap: 44, columnGap: 64 },
    ),
  );
  const neighbors = computed(() => adjacentMapNodeIds(props.map?.edges ?? [], props.selectedId));

  const origin = computed(() =>
    mapViewportOrigin(layout().width, layout().height, viewW(), viewH(), {
      zoom: zoom(),
      panX: panX(),
      panY: panY(),
    }),
  );

  const setPan = (nextX: number, nextY: number) => {
    const z = zoom();
    const mx = Math.max(0, layout().width * z - viewW());
    const my = Math.max(0, layout().height * z - viewH());
    panX.set(Math.min(Math.max(0, nextX), mx));
    panY.set(Math.min(Math.max(0, nextY), my));
  };
  const panBy = (dx: number, dy: number) => setPan(panX() + dx, panY() + dy);
  const resetView = () => {
    zoom.set(1);
    panX.set(0);
    panY.set(0);
  };

  const applyZoomAround = (nextZoom: number, anchorX: number, anchorY: number) => {
    const next = zoomMapAround(
      { zoom: zoom(), panX: panX(), panY: panY() },
      nextZoom,
      anchorX,
      anchorY,
      layout().width,
      layout().height,
      viewW(),
      viewH(),
    );
    zoom.set(next.zoom);
    panX.set(next.panX);
    panY.set(next.panY);
  };

  const setZoomCentered = (nextZoom: number) =>
    applyZoomAround(nextZoom, viewW() / 2, viewH() / 2);

  const fitWidth = () => {
    const w = layout().width;
    if (w <= 0) return;
    const target = w <= viewW() ? 1 : clampMapZoom((viewW() - 24) / w);
    zoom.set(target);
    panX.set(0);
    panY.set(0);
  };

  let lastFocusSeq = 0;
  effect(() => {
    const req = props.focusRequest;
    if (!req || req.seq === lastFocusSeq) return;
    lastFocusSeq = req.seq;
    const timer = setTimeout(() => {
      const box = layout().boxes[req.id];
      if (!box) return;
      const z = zoom();
      setPan((box.x + box.w / 2) * z - viewW() / 2, (box.y + box.h / 2) * z - viewH() / 2);
    }, 0);
    return () => clearTimeout(timer);
  });

  let lastScope: string | undefined;
  effect(() => {
    const scope = props.map?.scope ?? "";
    if (scope === lastScope) return;
    lastScope = scope;
    const timer = setTimeout(() => resetView(), 0);
    return () => clearTimeout(timer);
  });

  return (
    <View class="flex-1 flex-col" style={{ flex: 1, minWidth: 0, minHeight: 0 }}>
      <CodeMapLegend
        unresolvedImports={props.map?.unresolved_imports ?? 0}
        direction={direction()}
        zoom={zoom()}
        onToggleDirection={() => {
          direction.set(direction() === "rows" ? "columns" : "rows");
          resetView();
        }}
        onPanX={(dx) => panBy(dx, 0)}
        onPanY={(dy) => panBy(0, dy)}
        onReset={resetView}
        onZoomIn={() => setZoomCentered(zoom() * 1.25)}
        onZoomOut={() => setZoomCentered(zoom() / 1.25)}
        onZoomReset={resetView}
        onFitWidth={fitWidth}
      />
      <View class="flex-1 relative" style={{ minHeight: 0 }}>
        <If when={!props.hasProject}>
          <View class="flex-1 items-center justify-center p-6" testID="code-map-empty-project">
            <View class="rounded-[12px] border border-border bg-surface px-5 py-4" style={{ maxWidth: 420 }}>
              <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 20 }}>
                {t("graph.mapSelectProjectHint")}
              </Text>
            </View>
          </View>
        </If>

        <If when={props.hasProject && props.map === null && props.busy}>
          <View class="flex-1 items-center justify-center gap-2" testID="code-map-loading">
            <View class="animate-spin text-muted-foreground motion-reduce:animate-none">
              <Icon name="loader-circle" size={16} />
            </View>
            <Text class="text-[12px] text-muted-foreground">{t("graph.mapLoading")}</Text>
          </View>
        </If>

        <If when={props.hasProject && (props.map?.nodes.length ?? 0) === 0 && !(props.map === null && props.busy)}>
          <View class="flex-1 items-center justify-center p-6" testID="code-map-empty-map">
            <Text class="text-[12px] text-muted-foreground">{t("graph.mapEmptyModules")}</Text>
          </View>
        </If>

        <If when={props.hasProject && (props.map?.nodes.length ?? 0) > 0}>
          <View
            class="overflow-hidden"
            testID="code-map-viewport"
            onLayout={(e) => {
              const w = e.bounds.size.width;
              const h = e.bounds.size.height;
              if (w > 0) viewW.set(w);
              if (h > 0) viewH.set(h);
            }}
            onWheel={(e) => {
              if (e.modifiers.control || e.modifiers.platform) {
                const factor = Math.exp(-e.delta.y * (e.deltaMode === "lines" ? 0.08 : 0.004));
                applyZoomAround(zoom() * factor, e.position.x, e.position.y);
                return;
              }
              const unit = e.deltaMode === "lines" ? 32 : 1;
              let dx = e.delta.x * unit;
              let dy = e.delta.y * unit;
              if (e.modifiers.shift && dx === 0) {
                dx = dy;
                dy = 0;
              }
              panBy(dx, dy);
            }}
            onPinch={(e) => {
              applyZoomAround(zoom() * (1 + e.delta), e.position.x, e.position.y);
            }}
            style={{ position: "absolute", left: 0, top: 0, right: 0, bottom: 0 }}
          >
            <View
              style={{
                position: "absolute",
                left: origin().left,
                top: origin().top,
                width: layout().width,
                height: layout().height,
                scale: zoom(),
                transformOrigin: [0, 0],
              }}
            >
              <CodeMapEdgesCanvas
                layout={layout()}
                selectedId={props.selectedId}
                colors={colors()}
                weights={weights()}
              />

              <Each of={layout().bands} key={(band) => band.layer}>
                {(band) => (
                  <View
                    class="flex-row items-center"
                    style={{
                      position: "absolute",
                      left: headerPillBox(band()).x,
                      top: headerPillBox(band()).y,
                      height: headerPillBox(band()).h,
                      borderRadius: 10,
                      paddingLeft: 8,
                      paddingRight: 10,
                      gap: 6,
                      backgroundColor: laneHeaderFill(colors(), band().layer),
                      borderWidth: 1,
                      borderColor: laneDivider(colors()),
                    }}
                  >
                    <View
                      style={{
                        width: 7,
                        height: 7,
                        borderRadius: 4,
                        backgroundColor: layerAccentColor(colors(), band().layer),
                      }}
                    />
                    <Text style={{ fontSize: 11, lineHeight: 14, fontWeight: 600, color: colors().foreground }}>
                      {t("graph.mapLayerColumn", { n: band().layer + 1 })}
                    </Text>
                  </View>
                )}
              </Each>

              <Each of={props.map?.nodes ?? []} key={(node) => node.id}>
                {(node) => (
                  <CodeMapNodeCard
                    node={node()}
                    box={layout().boxes[node().id]}
                    summary={props.summaryFor(node())}
                    selected={props.selectedId === node().id}
                    neighbor={neighbors().has(node().id)}
                    colors={colors()}
                    onSelect={props.onSelect}
                    onDrill={props.onDrill}
                  />
                )}
              </Each>
            </View>
          </View>
        </If>
      </View>
    </View>
  );
}
