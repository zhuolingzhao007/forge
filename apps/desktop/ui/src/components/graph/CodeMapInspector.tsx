import { Scroll, Text, View } from "nsh";
import type { CodeMapNode } from "../../api/generated";
import { t } from "../../i18n";
import { Btn } from "../../ui/primitives";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import {
  codeMapFullSummary,
  codeMapHasStaleAi,
  codeMapSourceLabel,
} from "../../lib/codeMapModel";
import { SymbolDetail, type GraphPanelState } from "./SymbolDetail";
import { CodeMapModulePanel } from "./CodeMapModulePanel";
import { CodeMapFilePanel } from "./CodeMapFilePanel";
import { CodeMapSection } from "./CodeMapSection";

/** Right-hand inspector composing symbol, file and module views according to current selection. */
export function CodeMapInspector(props: {
  s: GraphPanelState;
  onGoVerify: () => void;
  onDiscuss: (node: CodeMapNode) => void;
}) {
  const s = props.s;
  const revision = () => s.codeMap()?.metadata.graph_revision;
  const selectedNode = () => {
    const id = s.codeMapSelectedId();
    if (!id) return null;
    return (s.codeMap()?.nodes || []).find((node) => node.id === id) || null;
  };
  const selectedModules = () => {
    const n = selectedNode();
    return n && n.kind !== "file" ? [n] : [];
  };
  const selectedFiles = () => {
    const n = selectedNode();
    return n && n.kind === "file" ? [n] : [];
  };
  const inspectorKey = () => `${s.graphSymbolActive() ? "symbol" : "node"}:${s.codeMapSelectedId() ?? ""}`;

  return (
    <View
      testID="code-map-inspector"
      class="border-l border-border bg-surface min-w-0"
      style={{ width: 300, minWidth: 240, maxWidth: 320, flexShrink: 1, minHeight: 0 }}
    >
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View class="flex-col p-3">
          <SwitchView identity={inspectorKey()} preset={DETAIL_IN} class="flex-col gap-2.5">
            <If when={s.graphSymbolActive()}>
              <Btn variant="pill" testID="code-map-close-symbol" onPress={() => s.clearCodeMapSymbol()}>
                <Text class="text-[11.5px] text-foreground">{t("graph.mapCloseSymbol")}</Text>
              </Btn>
              <SymbolDetail s={s} />
            </If>

            <If when={!s.graphSymbolActive() && selectedFiles().length > 0}>
              <Each of={selectedFiles()} key={(node) => node.id}>
                {(node) => (
                  <CodeMapFilePanel
                    node={node()}
                    symbols={s.fileSymbols()}
                    busy={s.fileSymbolsBusy()}
                    onOpenFile={(path) => void s.openFileReview(path)}
                    onSelectSymbol={(sym) => void s.openCodeMapSymbol(sym)}
                  />
                )}
              </Each>
            </If>

            <If when={!s.graphSymbolActive() && selectedModules().length > 0}>
              <Each of={selectedModules()} key={(node) => node.id}>
                {(node) => (
                  <CodeMapModulePanel
                    node={node()}
                    nodes={s.codeMap()?.nodes ?? []}
                    edges={s.codeMap()?.edges ?? []}
                    summary={codeMapFullSummary(node(), s.aiSummaries(), revision())}
                    sourceLabel={codeMapSourceLabel(node(), s.aiSummaries(), revision())}
                    staleAi={codeMapHasStaleAi(node(), s.aiSummaries(), revision())}
                    onSelectNode={(id) => s.selectCodeMapNode(id)}
                    onDrill={(path) => void s.setCodeMapScope(path)}
                    onOpenFile={(path) => void s.openFileReview(path)}
                    onGoVerify={props.onGoVerify}
                    onDiscuss={props.onDiscuss}
                  />
                )}
              </Each>
            </If>

            <If when={!s.graphSymbolActive() && selectedNode() === null}>
              <View testID="code-map-overview">
                <CodeMapSection title={t("graph.mapOverviewTitle")}>
                  <Text class="text-[11.5px] text-muted-foreground px-1 pb-1" style={{ lineHeight: 18 }}>
                    {t("graph.mapOverviewHint")}
                  </Text>
                </CodeMapSection>
              </View>
            </If>
          </SwitchView>
        </View>
      </Scroll>
    </View>
  );
}
