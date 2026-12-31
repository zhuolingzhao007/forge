import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { StoreCore } from "../../state/core";
import type { EvolutionState } from "../../state/evolution";
import { relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import {
  insightAreaLabel,
  insightPriorityLabel,
  insightPriorityTone,
  targetLabel,
} from "./labels";
import { t } from "../../i18n";

/** Evolution Center panel: AI analysis over historical runs and missions. */
export function InsightsPanel(props: { state: EvolutionState & Pick<StoreCore, "project"> }) {
  const s = props.state;
  const result = () => s.evolutionInsights();
  const appliedId = (index: number): string => s.evolutionInsightsApplied()[index] || "";
  const rows = () =>
    (result()?.findings || []).map((finding, index) => ({ finding, index }));
  const pendingCount = () => rows().filter((row) => !appliedId(row.index)).length;

  return (
    <SwitchView identity={s.evolutionInsightsBusy() ? "loading" : result() ? String(result()!.generatedAt) : "empty"} preset={DETAIL_IN}
      class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID="evolution-insights"
    >
      <View class="flex-row items-center gap-2">
        <View class="text-accent">
          <Icon name="sparkles" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
          {t("action.aiAnalyzePastTasks")}
        </Text>
        <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
          {t("evolution.optimizationReportDesc")}
        </Text>
        <If when={!!result()}>
          <Btn variant="pill" onPress={() => s.clearEvolutionInsights()} testID="evolution-insights-clear">
            <Text class="text-[11.5px] text-foreground">{t("action.clear")}</Text>
          </Btn>
        </If>
        <If when={!!result() && pendingCount() > 0}>
          <Btn
            variant="pill"
            disabled={s.evolutionInsightsBusy()}
            onPress={() => void s.applyAllEvolutionInsights()}
            testID="evolution-insights-apply-all"
          >
            <Text class="text-[11.5px] text-foreground">
              {t("evolution.createAllProposals", { count: pendingCount() })}
            </Text>
          </Btn>
        </If>
        <Btn
          variant="primary"
          disabled={s.evolutionInsightsBusy()}
          onPress={() => void s.analyzeEvolutionInsights()}
          testID="evolution-insights-analyze"
        >
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
            {s.evolutionInsightsBusy() ? t("status.analyzingTitle") : result() ? t("action.reanalyze") : t("action.analyzeHistory")}
          </Text>
        </Btn>
      </View>

      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Text class="text-[11px] text-muted-foreground">{t("common.analysisScope")}</Text>
        <Btn
          variant="pill"
          style={{ height: 24 }}
          active={s.insightsScope() === "project" && !!s.project()}
          disabled={!s.project() || s.evolutionInsightsBusy()}
          onPress={() => s.setInsightsScope("project")}
          testID="insights-scope-project"
        >
          <Text class="text-[11px]">{s.project() ? t("project.thisProjectName", { name: s.project()!.name }) : t("project.thisProjectNoneSelected")}</Text>
        </Btn>
        <Btn
          variant="pill"
          style={{ height: 24 }}
          active={s.insightsScope() === "global" || !s.project()}
          disabled={s.evolutionInsightsBusy()}
          onPress={() => s.setInsightsScope("global")}
          testID="insights-scope-global"
        >
          <Text class="text-[11px]">{t("project.allProjects")}</Text>
        </Btn>
        <Text class="text-[11px] text-faint">
          {s.insightsScope() === "project" && s.project()
            ? t("cost.projectScopeHint")
            : t("evolution.crossProjectHint")}
        </Text>
      </View>

      <If when={s.evolutionInsightsBusy() && !result()}>
        <Text class="text-[11.5px] text-muted-foreground">
          {t("evolution.aiAnalyzingHistoryHint")}
        </Text>
      </If>

      <If when={!!result()}>
        <View class="flex-col gap-2">
          <Text class="text-[11px] text-faint">
            {t("lab.analyzedSummary", { runs: result()!.analyzed.runs, missions: result()!.analyzed.missions, obs: result()!.analyzed.observations })}
            {result()!.analyzed.scope
              ? t("git.diffScope", { scope: result()!.analyzed.scope === "project" ? t("project.thisProjectLabel") : t("project.allProjects") })
              : ""}
            {result()!.generatedAt > 0 ? " · " + relativeTime(result()!.generatedAt) : ""}
            {result()!.analyzed.truncated ? t("common.dataTruncated") : ""}
          </Text>
          <View class="rounded-[8px] border border-border bg-background px-2.5 py-2">
            <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
              {result()!.summary}
            </Text>
          </View>
          <If when={result()!.findings.length === 0}>
            <Text class="text-[11.5px] text-muted-foreground">
              {t("evolution.noSuggestionsHint")}
            </Text>
          </If>
          <Each of={rows()} key={(row) => String(row.index)}>
            {(row, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25}
                class="flex-col gap-1.5 rounded-[8px] border border-border bg-background px-2.5 py-2"
                testID={"insight-card-" + row().index}
              >
                <View class="flex-row items-center gap-1.5 flex-wrap">
                  <Chip
                    label={insightPriorityLabel(row().finding.priority)}
                    tone={insightPriorityTone(row().finding.priority)}
                  />
                  <Chip label={insightAreaLabel(row().finding.area)} tone="accent" />
                  <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
                    {row().finding.title}
                  </Text>
                  <Text class="text-[11px] text-faint">
                    {t("common.willGenerate")}{targetLabel(row().finding.targetKind)}
                  </Text>
                </View>
                <If when={row().finding.evidence !== ""}>
                  <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                    {t("common.evidenceLabel")}{row().finding.evidence}
                  </Text>
                </If>
                <If when={row().finding.suggestion !== ""}>
                  <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>
                    {t("common.suggestionLabel")}{row().finding.suggestion}
                  </Text>
                </If>
                <View class="flex-row items-center gap-1.5">
                  <If when={appliedId(row().index) === ""}>
                    <If when={row().finding.targetKind === "team"}>
                      <Text class="text-[11px] text-faint">{t("mission.scopeGlobal")}</Text>
                    </If>
                    <If when={row().finding.targetKind !== "team"}>
                      <View class="flex-row items-center gap-1">
                        <Btn
                          variant="pill"
                          style={{ height: 24 }}
                          active={s.insightScopeModeOf(row().index) === "project"}
                          disabled={!s.project() || s.evolutionInsightsBusy()}
                          onPress={() => s.setInsightScope(row().index, "project")}
                          testID={"insight-scope-project-" + row().index}
                        >
                          <Text class="text-[11px]">{t("project.thisProjectLabel")}</Text>
                        </Btn>
                        <Btn
                          variant="pill"
                          style={{ height: 24 }}
                          active={s.insightScopeModeOf(row().index) === "global"}
                          disabled={s.evolutionInsightsBusy()}
                          onPress={() => s.setInsightScope(row().index, "global")}
                          testID={"insight-scope-global-" + row().index}
                        >
                          <Text class="text-[11px]">{t("common.global")}</Text>
                        </Btn>
                      </View>
                    </If>
                  </If>
                  <If when={appliedId(row().index) === ""}>
                    <Btn
                      variant="pill"
                      disabled={s.evolutionInsightsBusy()}
                      onPress={() => void s.applyEvolutionInsight(row().index)}
                      testID={"insight-apply-" + row().index}
                    >
                      <Text class="text-[11.5px] text-foreground">{t("action.createProposal")}</Text>
                    </Btn>
                  </If>
                  <If when={appliedId(row().index) !== ""}>
                    <Chip label={t("evolution.proposalCreated")} tone="success" />
                    <Text class="text-[11px] text-faint font-mono truncate">
                      {appliedId(row().index).slice(0, 8)}
                    </Text>
                  </If>
                </View>
              </EntryView>
            )}
          </Each>
        </View>
      </If>
    </SwitchView>
  );
}
