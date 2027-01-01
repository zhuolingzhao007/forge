import { SwitchView } from "../../ui/MotionView";
import { COLOR_MOTION_CLASS, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { FilesState } from "../../state/files";
import type { GraphState } from "../../state/graph";
import type { GraphContextItem } from "../../types";
import { Btn, Chip, FormSelect } from "../../ui/primitives";
import { t } from "../../i18n";

/** Impact tab: transitive affected files and related tests for the selected symbol. */
export function ImpactPanel(props: {
  s: Pick<GraphState, "graphBusy" | "graphDepth" | "graphImpact" | "runGraphImpact" | "setGraphDepth">
    & Pick<FilesState, "openFileReview">;
  item: () => GraphContextItem;
}) {
  const s = props.s;
  const report = () => s.graphImpact()?.report || null;
  const files = () => report()?.affected_files || [];
  const tests = () => report()?.tests || [];
  return (
    <SwitchView identity={s.graphBusy() ? "loading" : report() ? report()!.symbol.path + ":" + report()!.total_files + ":" + files().map((file) => file.path).join("|") : "empty"} preset={DETAIL_IN} testID="graph-impact-motion" class="flex-col gap-3">
      <View class="flex-row items-center gap-2 flex-wrap rounded-[10px] border border-border bg-surface px-3 py-2.5">
        <Text class="text-[12px] text-muted-foreground">{t("graph.transitiveDepth")}</Text>
        <View style={{ width: 108 }}>
          <FormSelect
            value={s.graphDepth()}
            items={[
              { value: "1", title: t("graph.oneHop") },
              { value: "2", title: t("graph.twoHops") },
              { value: "3", title: t("graph.threeHops") },
              { value: "4", title: t("graph.hopsCount") },
            ]}
            onChange={(v) => s.setGraphDepth(v)}
            accessibilityLabel={t("graph.impactDepthLabel")}
            testID="graph-depth"
          />
        </View>
        <Btn variant="pill" disabled={s.graphBusy()} onPress={() => void s.runGraphImpact()} testID="graph-impact-refresh">
          <Icon name="refresh-cw" size={11} />
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {s.graphBusy() ? t("status.analyzingTitle") : t("action.reanalyze")}
          </Text>
        </Btn>
        <Text class="text-[11px] text-faint flex-1">{t("graph.affectedFilesDesc")}</Text>
      </View>

      <If when={s.graphBusy() && report() === null}>
        <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="animate-spin text-accent motion-reduce:animate-none">
            <Icon name="loader-circle" size={13} />
          </View>
          <Text class="text-[12px] text-muted-foreground">{t("graph.analyzingImpact", { name: props.item().symbol.name })}</Text>
        </View>
      </If>

      <If when={report() !== null}>
        <View class="flex-row items-center gap-2 flex-wrap rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <Chip label={t("graph.symbolLabel", { name: report()!.symbol.name })} tone="accent" />
          <Text class="text-[12px] text-muted-foreground">
            {t("graph.impactStats", { files: report()!.total_files, tests: tests().length })}
          </Text>
          <If when={report()!.truncated}>
            <Chip label={t("status.truncated")} tone="warning" />
          </If>
        </View>
      </If>

      <If when={report() !== null}>
        <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3 py-3">
          <View class="flex-row items-center gap-1.5 pb-1">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("git.affectedFiles")}</Text>
            <Chip label={`${files().length}`} />
          </View>
          <If when={files().length === 0}>
            <Text class="text-[12px] text-muted-foreground">{t("graph.noReferencesAtDepth")}</Text>
          </If>
          <Each of={files()} key={(file) => file.path}>
            {(file) => (
              <View
                class={"flex-row items-center gap-2 rounded-[7px] px-2 py-[5px] hover:bg-surface-2 " + COLOR_MOTION_CLASS}
                role="button"
                accessibilityLabel={t("action.viewFileNamed", { path: file().path })}
                onPress={() => void s.openFileReview(file().path)}
              >
                <Chip label={t("common.distance", { n: file().distance })} />
                <Text class="font-mono text-[11.5px] text-accent flex-1 truncate">{file().path}</Text>
                <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 200 }}>
                  {file().reason || ""}
                </Text>
              </View>
            )}
          </Each>
        </View>
      </If>

      <If when={report() !== null}>
        <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3 py-3">
          <View class="flex-row items-center gap-1.5 pb-1">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("graph.relatedTests")}</Text>
            <Chip label={`${tests().length}`} />
          </View>
          <If when={tests().length === 0}>
            <Text class="text-[12px] text-muted-foreground">{t("graph.noReferencingTests")}</Text>
          </If>
          <Each of={tests()} key="index">
            {(path) => (
              <View
                class={"flex-row items-center gap-2 rounded-[7px] px-2 py-[5px] hover:bg-surface-2 " + COLOR_MOTION_CLASS}
                role="button"
                accessibilityLabel={t("action.viewTestFile", { path: path() })}
                onPress={() => void s.openFileReview(path())}
              >
                <View class="text-muted-foreground">
                  <Icon name="file" size={12} />
                </View>
                <Text class="font-mono text-[11.5px] text-accent flex-1 truncate">{path()}</Text>
              </View>
            )}
          </Each>
        </View>
      </If>
    </SwitchView>
  );
}
