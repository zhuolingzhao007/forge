import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { FilesState } from "../../state/files";
import type { GraphState } from "../../state/graph";
import type { GraphContextItem } from "../../types";
import { graphFreshnessLabel } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { ContextPanel } from "./ContextPanel";
import { ImpactPanel } from "./ImpactPanel";
import { t } from "../../i18n";

export type GraphPanelState = GraphState & Pick<FilesState, "openFileReview">;

function EmptyGuide() {
  return (
    <EntryView preset={CARD_IN} class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-4 py-4">
      <View class="flex-row items-center gap-2">
        <View class="text-accent">
          <Icon name="git-branch" size={15} />
        </View>
        <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>{t("graph.usageGuideTitle")}</Text>
      </View>
      <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 21 }}>
        {t("graph.searchSymbolStep")}{"\n"}
        {t("graph.symbolClickHint")}{"\n"}
        {t("graph.openFileStep")}{"\n"}
        {t("graph.impactGuideStep")}
      </Text>
      <Text class="text-[11.5px] text-faint" style={{ lineHeight: 18 }}>
        {t("graph.researchAfterEditHint")}
      </Text>
    </EntryView>
  );
}

/** Right-hand pane of the Code Graph page: selected symbol overview with detail / impact tabs. */
export function SymbolDetail(props: { s: GraphPanelState }) {
  const s = props.s;
  const ctx = () => s.graphContext()?.context || null;
  const item = () => (ctx()?.results || [])[0] || null;
  const tabClass = (tab: "context" | "impact") =>
    "text-[11.5px] " + (s.graphTab() === tab ? "text-primary-foreground" : "text-foreground");

  return (
    <SwitchView identity={s.graphTab()} preset={DETAIL_IN} testID="graph-tab-motion" class="flex-col gap-3">
      <If when={item() !== null}>
        <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="flex-row items-center gap-2 flex-wrap">
            <Chip label={item()!.symbol.kind} />
            <Text class="font-mono text-[14px] text-foreground truncate" style={{ fontWeight: 650, flex: 1, minWidth: 0 }}>
              {item()!.symbol.name}
            </Text>
            <Chip
              label={graphFreshnessLabel(item()!.freshness)}
              tone={item()!.freshness === "current" ? "success" : "warning"}
            />
            <Btn variant="pill" onPress={() => void s.openFileReview(item()!.symbol.path)} testID="graph-open-file">
              <Icon name="file" size={11} />
              <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.viewFile")}</Text>
            </Btn>
          </View>
          <Text class="font-mono text-[11.5px] text-muted-foreground truncate">
            {item()!.symbol.path}:{item()!.symbol.line}{item()!.symbol.end_line ? `–${item()!.symbol.end_line}` : ""}
          </Text>
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="font-mono text-[11.5px] text-foreground">{item()!.signature}</Text>
          </View>
          <View class="flex-row items-center gap-1.5">
            <Btn
              variant={s.graphTab() === "context" ? "primary" : "pill"}
              onPress={() => s.setGraphTab("context")}
              testID="graph-tab-context"
              style={{ height: 28 }}
            >
              <Text class={tabClass("context")} style={{ fontWeight: 550 }}>{t("graph.symbolDetails")}</Text>
            </Btn>
            <Btn
              variant={s.graphTab() === "impact" ? "primary" : "pill"}
              onPress={() => s.setGraphTab("impact")}
              testID="graph-tab-impact"
              style={{ height: 28 }}
            >
              <Text class={tabClass("impact")} style={{ fontWeight: 550 }}>{t("graph.impactTab")}</Text>
            </Btn>
            <View style={{ flex: 1 }} />
            <If when={s.graphBusy()}>
              <View class="animate-spin text-muted-foreground motion-reduce:animate-none">
                <Icon name="loader-circle" size={12} />
              </View>
            </If>
          </View>
        </View>

        <If when={s.graphTab() === "context"}>
          <ContextPanel s={s} item={() => item() as GraphContextItem} />
        </If>
        <If when={s.graphTab() === "impact"}>
          <ImpactPanel s={s} item={() => item() as GraphContextItem} />
        </If>

        <View class="rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {t("graph.referenceInferenceNote")}
          </Text>
        </View>
      </If>

      <If when={item() === null && s.graphBusy()}>
        <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="animate-spin text-accent motion-reduce:animate-none">
            <Icon name="loader-circle" size={13} />
          </View>
          <Text class="text-[12px] text-muted-foreground">{t("status.queryingSymbol")}</Text>
        </View>
      </If>

      <If when={item() === null && !s.graphBusy() && ctx() !== null}>
        <View class="flex-col gap-1.5 rounded-[10px] border border-warning bg-warning-weak px-3.5 py-3">
          <Text class="text-[12.5px] text-warning" style={{ fontWeight: 600 }}>{t("graph.symbolNotFound")}</Text>
          <Text class="text-[12px] text-warning">
            {(ctx()?.symbols_not_found || []).join(", ") || t("common.checkSpellingHint")}
          </Text>
        </View>
      </If>

      <If when={item() === null && !s.graphBusy() && ctx() === null}>
        <EmptyGuide />
      </If>
    </SwitchView>
  );
}
