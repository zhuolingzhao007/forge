import { Scroll, Text, View, computed } from "nsh";
import { Icon } from "ui-native";
import type { CodeMapNode, CodeMapResponse } from "../../api/generated";
import { computeCodeMapLayout } from "../../lib/codeMapLayout";
import { adjacentMapNodeIds } from "../../lib/codeMapModel";
import { t } from "../../i18n";
import { CodeMapNodeCard } from "./CodeMapCard";
import { CodeMapEdgesCanvas, CodeMapLegend } from "./CodeMapEdgesCanvas";

/** Board surface: legend, empty/loading states, layered cards and dependency edge canvas. */
export function CodeMapBoard(props: {
  map: CodeMapResponse | null;
  busy: boolean;
  hasProject: boolean;
  selectedId: string | null;
  summaryFor: (node: CodeMapNode) => string;
  onSelect: (id: string) => void;
  onDrill: (path: string) => void;
}) {
  const layout = computed(() =>
    computeCodeMapLayout(props.map ?? { nodes: [], edges: [] }, { padTop: 44, rowGap: 48, columnGap: 64 }),
  );
  const neighbors = computed(() => adjacentMapNodeIds(props.map?.edges ?? [], props.selectedId));

  return (
    <View class="flex-1 flex-col" style={{ flex: 1, minWidth: 0, minHeight: 0 }}>
      <CodeMapLegend unresolvedImports={props.map?.unresolved_imports ?? 0} />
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
          <Scroll horizontal={true} class="flex-1" style={{ minHeight: 0 }}>
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View
                style={{
                  position: "relative",
                  width: layout().width,
                  height: layout().height,
                  flexShrink: 0,
                }}
              >
                <CodeMapEdgesCanvas layout={layout()} selectedId={props.selectedId} />
                <Each of={layout().columns} key={(col) => col.layer}>
                  {(col, index) => (
                    <View style={{ position: "absolute", left: col().x, top: 12, width: col().w }}>
                      <Text class="text-[11px] text-faint" style={{ fontWeight: 600 }}>
                        {t("graph.mapLayerColumn", { n: index() + 1 })}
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
                      onSelect={props.onSelect}
                      onDrill={props.onDrill}
                    />
                  )}
                </Each>
              </View>
            </Scroll>
          </Scroll>
        </If>
      </View>
    </View>
  );
}
