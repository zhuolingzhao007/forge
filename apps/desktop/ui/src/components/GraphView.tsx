import { SwitchView } from "../ui/MotionView";
import { DETAIL_IN } from "../ui/motion";
import { effect, Scroll, signal, Text, View } from "nsh";
import type { ScrollRef } from "nsh";
import { Input } from "../ui/input";
import { Button } from "../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../ui/motion";
import { Icon } from "ui-native";
import type { StoreCore } from "../state/core";
import type { CodeSymbol } from "../types";
import { graphFreshnessLabel } from "../ui/format";
import { NoticeBar, PageContent, PageHeader, PageView } from "../ui/page";
import { Btn, Chip } from "../ui/primitives";
import { SymbolDetail, type GraphPanelState } from "./graph/SymbolDetail";
import { t } from "../i18n";

/** Code Graph page: browse/search project symbols on the left, inspect context and impact on the right. */
export function GraphView(props: { state: GraphPanelState & Pick<StoreCore, "project" | "notice"> }) {
  const s = props.state;
  const detailRef = signal<ScrollRef>();
  let lastSelected = "";
  const selected = () => (s.graphContext()?.context.results || [])[0]?.symbol || null;
  const symbolCount = () => `${s.graphResults().length}${s.graphResultsTruncated() ? "+" : ""}`;
  const isSelected = (sym: CodeSymbol) => {
    const cur = selected();
    return !!cur && cur.path === sym.path && cur.name === sym.name && cur.line === sym.line;
  };
  effect(() => {
    const cur = selected();
    const key = cur ? cur.path + ":" + cur.line + ":" + cur.name : "";
    if (key !== lastSelected) {
      lastSelected = key;
      // Each symbol starts at its header rather than keeping the previous scroll offset.
      detailRef()?.scrollTo({ y: 0, animated: false });
    }
  });
  return (
    <PageView>
      <PageHeader title={t("graph.title")} sub={t("graph.symbolSearchHint")} />
      <NoticeBar message={() => s.notice()} />
      <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
        <View class="flex-col border-r border-border bg-surface" style={{ width: 320, flexShrink: 0, minHeight: 0 }}>
          <View class="flex-col gap-2 border-b border-border px-3 py-2.5">
            <View class="flex-row items-center gap-2">
              <Input
                value={s.graphQuery()}
                onChange={(e) => s.setGraphQuery(e.value)}
                onSubmit={() => void s.searchGraphSymbols()}
                placeholder={t("graph.searchSymbolPlaceholder")}
                accessibilityLabel={t("graph.searchSymbols")}
                testID="graph-search"
                style={{ height: 32, flex: 1, minWidth: 0 }}
              />
              <Btn
                variant="primary"
                disabled={s.graphListBusy() || s.project() === null}
                onPress={() => void s.searchGraphSymbols()}
                testID="graph-search-button"
                style={{ height: 32, flexShrink: 0 }}
              >
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.search")}</Text>
              </Btn>
            </View>
            <View class="flex-row items-center gap-2">
              <Text class="text-[11px] text-faint flex-1 truncate">
                {s.graphListBusy()
                  ? t("graph.searchingSymbols")
                  : s.project() === null
                    ? t("project.noProjectSelected")
                    : t("graph.symbolCount", { n: symbolCount() })}
              </Text>
              {s.graphMetadata() ? (
                <Text class="text-[11px] text-faint truncate">
                  {t("evolution.revisionLabel", { v: s.graphMetadata()!.graph_revision, f: graphFreshnessLabel(s.graphMetadata()!.freshness) })}
                </Text>
              ) : null}
            </View>
            <If when={!!s.graphMetadata()}>
              <If when={!!s.graphMetadata()?.incomplete_reasons.length}>
                <View class="rounded-[6px] bg-warning-weak px-2 py-1.5" style={{ minWidth: 0 }}>
                  <Text class="text-[10.5px] text-warning" style={{ lineHeight: 15, minWidth: 0 }}>{s.graphMetadata()?.incomplete_reasons.join("，")}</Text>
                </View>
              </If>
            </If>
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <SwitchView identity={s.graphResults().map((sym) => sym.path + ":" + sym.line + ":" + sym.name).join("|")} preset={DETAIL_IN} testID="graph-results-motion" class="flex-col gap-[2px] p-1.5">
              <If when={s.project() === null}>
                <Text class="text-[12px] text-muted-foreground p-3" style={{ lineHeight: 18 }}>
                  {t("graph.selectProjectHint")}
                </Text>
              </If>
              <If when={s.project() !== null && !s.graphListBusy() && s.graphResults().length === 0}>
                <Text class="text-[12px] text-muted-foreground p-3" style={{ lineHeight: 18 }}>
                  {t("graph.noMatchingSymbolsHint")}
                </Text>
              </If>
              <Each of={s.graphResults()} key={(sym) => sym.path + ":" + sym.line + ":" + sym.name}>
                {(sym) => (
                  <Button variant="ghost"
                    class={
                      "h-auto w-full flex-col items-stretch justify-start gap-[2px] rounded-[7px] px-2 py-[6px] text-left whitespace-normal active:scale-100 " + COLOR_MOTION_CLASS + " " +
                      (isSelected(sym()) ? "bg-accent-weak hover:bg-accent-weak" : "hover:bg-surface-2")
                    }
                    role="button"
                    accessibilityLabel={t("graph.viewSymbol", { name: sym().name, path: sym().path + ":" + sym().line })}
                    onPress={() => void s.selectGraphSymbol(sym())}
                    testID={"graph-symbol-" + sym().path + "-" + sym().name + "-" + sym().line}
                  >
                    <View class="flex-row items-center gap-1.5" style={{ minWidth: 0 }}>
                      <Chip label={sym().kind} />
                      <Text class="font-mono text-[12px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                        {sym().name}
                      </Text>
                    </View>
                    <Text class="text-[11px] text-muted-foreground truncate">
                      {sym().path}:{sym().line}
                    </Text>
                  </Button>
                )}
              </Each>
            </SwitchView>
          </Scroll>
        </View>

        <Scroll ref={detailRef} class="flex-1" style={{ minHeight: 0 }}>
          <PageContent maxWidth={860} gap={12}>
            <SwitchView identity={selected() ? selected()!.path + ":" + selected()!.line + ":" + selected()!.name : "empty"} preset={DETAIL_IN} class="flex-col" testID="graph-detail-motion"><SymbolDetail s={s} /></SwitchView>
          </PageContent>
        </Scroll>
      </View>
    </PageView>
  );
}
