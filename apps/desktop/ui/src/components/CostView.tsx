import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import { Button } from "../ui/shadcn";
import { COLOR_MOTION_CLASS } from "../ui/motion";
import type { AppState } from "../store";
import type { ObservabilityRun } from "../types";
import { formatCost, formatDuration, formatTokens, relativeTime } from "../ui/format";
import { Btn, Chip, StatusDot } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";
import { t } from "../i18n";

function MetricCard(props: { value: () => string; label: string; hint?: () => string }) {
  return (
    <EntryView preset={CARD_IN} class="flex-1 flex-col gap-[1px] rounded-[9px] border border-border bg-surface px-3 py-2.5" style={{ minWidth: 0 }}>
      <Text class="text-[15px] text-foreground" style={{ fontWeight: 650 }}>{props.value()}</Text>
      <Text class="text-[11px] text-muted-foreground">{props.label}</Text>
      <If when={!!props.hint}>
        <Text class="text-[10.5px] text-faint truncate">{props.hint ? props.hint() : ""}</Text>
      </If>
    </EntryView>
  );
}

function pct(rate: number): string {
  return `${(Math.max(0, rate) * 100).toFixed(1)}%`;
}

/** Cost & usage settings section: aggregate metrics plus inline per-run request details. */
export function CostView(props: { state: AppState }) {
  const s = props.state;
  // undefined = follow server-selected run (e.g. TaskCockpit cost jump); null = user collapsed; string = explicit run.
  const selection = signal<string | null | undefined>(undefined);
  const obs = () => s.observability();
  const summary = () => obs()!.summary;
  const runs = () => (obs() ? obs()!.runs : []);
  const expandedRunId = () => {
    const v = selection();
    return v === undefined ? (obs()?.selectedRunId ?? null) : v;
  };
  const expandedRun = (): ObservabilityRun | null => {
    const id = expandedRunId();
    if (!id) return null;
    return runs().find((r) => r.runId === id) || null;
  };

  return (
    <SettingsPage
      title={t("nav.usageCost")}
      description={t("cost.metricsOverview")}
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <View class="flex-row items-center justify-between gap-2">
          <Text class="text-[11.5px] text-muted-foreground">
            {s.observabilityBusy() ? t("status.refreshing") : t("cost.localDataNote")}
          </Text>
          <Btn
            variant="pill"
            disabled={s.observabilityBusy()}
            onPress={() => void s.refreshObservability()}
            testID="observability-refresh"
          >
            <Icon name="refresh-cw" size={12} />
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.refresh")}</Text>
          </Btn>
        </View>

        <If when={!obs()}>
          <SwitchView identity={s.observabilityBusy() ? "loading" : "empty"} preset={DETAIL_IN} class="flex-col items-center gap-2 py-8">
            <View class="text-faint"><Icon name="cpu" size={28} /></View>
            <Text class="text-[12.5px] text-muted-foreground">
              {s.observabilityBusy() ? t("cost.aggregatingData") : t("evolution.noObservabilityData")}
            </Text>
          </SwitchView>
        </If>
        <If when={!!obs()}>
          <View class="flex-col gap-2">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>{t("cost.recentRunsOverview", { n: summary().runs })}</Text>
            <View class="flex-row gap-2">
              <MetricCard value={() => formatCost(summary().costUsd)} label={t("cost.totalCost")} />
              <MetricCard
                value={() => formatTokens(summary().totalTokens)}
                label={t("cost.totalTokens")}
                hint={() => t("cost.tokenBreakdown", { a: formatTokens(summary().inputTokens), b: formatTokens(summary().outputTokens), c: formatTokens(summary().cacheReadTokens) })}
              />
              <MetricCard
                value={() => pct(summary().cacheHitRate)}
                label={t("cost.cacheHitRate")}
                hint={() => t("cost.cacheReasoning", { a: formatTokens(summary().cacheWriteTokens), b: formatTokens(summary().reasoningTokens) })}
              />
              <MetricCard
                value={() => String(summary().modelRequests)}
                label={t("cost.modelRequests")}
                hint={() => t("cost.modelDuration", { d: formatDuration(summary().modelInferenceWallMs) })}
              />
            </View>
            <View class="flex-row gap-2">
              <MetricCard
                value={() => String(summary().toolCalls)}
                label={t("chat.toolCalls")}
                hint={() => t("mission.failedFilesSummary", { a: summary().failedToolCalls, b: summary().filesChanged })}
              />
              <MetricCard value={() => String(summary().duplicateFileReads)} label={t("common.duplicateReadsLabel")} hint={() => t("graph.repeatedFileRead")} />
              <MetricCard value={() => String(summary().duplicateCommands)} label={t("evolution.repeatedCommand")} hint={() => t("evolution.repeatedCommandsLabel")} />
              <MetricCard
                value={() => String(summary().editConflicts)}
                label={t("git.editConflicts")}
                hint={() => t("mission.resourceWait", { d: formatDuration(summary().resourceWaitMs) })}
              />
            </View>
          </View>

          <View class="flex-col gap-2">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 650 }}>{t("cost.recentRunsHint")}</Text>
            <If when={runs().length === 0}>
              <Text class="text-[12.5px] text-muted-foreground">{t("mission.noRunsYet")}</Text>
            </If>
            <Each of={runs()} key={(run) => run.runId}>
              {(run, index) => (
                <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col gap-2">
                  <Button variant="ghost"
                    class={
                      "h-auto w-full flex-col items-stretch justify-start gap-1 rounded-[9px] border px-3 py-2.5 text-left whitespace-normal active:scale-100 " + COLOR_MOTION_CLASS + " " +
                      (expandedRunId() === run().runId ? "border-primary bg-accent-weak hover:bg-accent-weak" : "border-border bg-surface hover:bg-surface-2")
                    }
                    role="button"
                    accessibilityLabel={t("cost.viewRequestDetails", { q: run().request })}
                    onPress={() => {
                      selection.set(run().runId);
                      void s.loadObservability(run().runId);
                    }}
                    testID={"obs-run-" + run().runId}
                  >
                    <View class="flex-row items-center gap-2">
                      <StatusDot status={run().status} />
                      <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                        {run().request}
                      </Text>
                      <Text class="font-mono text-[11.5px] text-foreground" style={{ flexShrink: 0 }}>{formatCost(run().costUsd)}</Text>
                    </View>
                    <View class="flex-row items-center gap-1.5 flex-wrap">
                      <Chip label={run().project} />
                      <Chip label={`${formatTokens(run().inputTokens + run().outputTokens)} tok`} />
                      <Chip label={t("common.cacheRatio", { r: pct(run().cacheHitRate) })} tone={run().cacheHitRate >= 0.5 ? "success" : "default"} />
                      <Chip label={t("cost.requestCount", { n: run().modelRequests })} />
                      <Chip label={t("time.duration", { d: formatDuration(run().wallMs) })} />
                      <If when={run().duplicateFileReads > 0}>
                        <Chip label={t("common.duplicateReadsN", { n: run().duplicateFileReads })} tone="warning" />
                      </If>
                      <If when={run().duplicateCommands > 0}>
                        <Chip label={t("chat.duplicateCommands", { n: run().duplicateCommands })} tone="warning" />
                      </If>
                      <If when={run().failedToolCalls > 0}>
                        <Chip label={t("chat.failedToolsCount", { n: run().failedToolCalls })} tone="danger" />
                      </If>
                      <If when={run().editConflicts > 0}>
                        <Chip label={t("git.conflictsCount", { n: run().editConflicts })} tone="danger" />
                      </If>
                      <View class="flex-1" />
                      <Text class="text-[10.5px] text-faint">{relativeTime(run().updatedAt)}</Text>
                    </View>
                    <Text class="text-[11px] text-faint truncate">
                      {run().model || t("common.unknownModel")}{run().agentId ? " · " + run().agentId : ""}
                    </Text>
                  </Button>

                  <If when={expandedRunId() === run().runId}>
                    <EntryView preset={DETAIL_IN} class="flex-col"><SwitchView identity={(expandedRunId() || "none") + ":" + (expandedRun() === null ? "loading" : "ready")} preset={DETAIL_IN} class="flex-col gap-2.5 rounded-[9px] border border-border bg-surface px-3 py-2.5" testID="cost-inline-detail">
                      <View class="flex-row items-center gap-2">
                        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("common.runDetails")}</Text>
                        <View class="flex-1" />
                        <Btn variant="pill" style={{ height: 24 }} onPress={() => selection.set(null)} testID="cost-detail-close">
                          <Text class="text-[11px] text-muted-foreground">{t("action.collapse")}</Text>
                        </Btn>
                      </View>
                      <If when={expandedRun() === null}>
                        <Text class="text-[12px] text-muted-foreground">{t("status.loadingRunDetails")}</Text>
                      </If>
                      <If when={expandedRun() !== null}>
                        <View class="flex-col gap-1.5">
                          <Text class="text-[11px] text-faint truncate">
                            {expandedRun()!.model || t("common.unknownModel")}{expandedRun()!.agentId ? " · " + expandedRun()!.agentId : ""}
                          </Text>
                          <View class="flex-row items-center gap-1.5 flex-wrap">
                            <Text class="text-[11px] text-faint">{t("cost.outputBreakdown")}</Text>
                            <Chip label={t("common.toolsVersion", { v: formatTokens(expandedRun()!.outputBreakdown.toolCallTokens) })} />
                            <Chip label={t("evolution.codeVersion", { v: formatTokens(expandedRun()!.outputBreakdown.codeTokens) })} />
                            <Chip label={t("common.descriptionValue", { v: formatTokens(expandedRun()!.outputBreakdown.explanationTokens) })} />
                            <Chip label={t("common.otherValue", { v: formatTokens(expandedRun()!.outputBreakdown.otherTokens) })} />
                            <Chip label={t("common.outputValue", { v: formatTokens(expandedRun()!.outputTokens) })} />
                            <Chip label={t("common.inferenceTime", { d: formatDuration(expandedRun()!.modelInferenceWallMs) })} />
                          </View>
                        </View>
                        <View class="flex-col gap-1.5 border-t border-border pt-2">
                          <Text class="text-[11.5px] text-muted-foreground" style={{ fontWeight: 600 }}>
                            {t("cost.perRequestDetails", { n: (obs()?.requests || []).length })}
                          </Text>
                          <If when={(obs()?.requests || []).length === 0}>
                            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                              {s.observabilityBusy() ? t("status.loadingRequestDetails") : t("cost.noRequestRecords")}
                            </Text>
                          </If>
                          <Each of={obs()?.requests || []} key="index">
                            {(req) => (
                              <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2 mb-1.5">
                                <View class="flex-row items-center gap-2">
                                  <Text class="font-mono text-[11px] text-faint truncate" style={{ maxWidth: 110 }}>
                                    {req().requestId || "-"}
                                  </Text>
                                  <Text class="text-[11.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                                    {req().model || "unknown model"}
                                  </Text>
                                  <Text class="font-mono text-[11.5px] text-foreground">{formatDuration(req().totalMs)}</Text>
                                </View>
                                <View class="flex-row items-center gap-1.5 flex-wrap">
                                  <Chip label={t("cost.inputTokensShort", { v: formatTokens(req().inputTokens || 0) })} />
                                  <Chip label={t("cost.outTokens", { v: formatTokens(req().outputTokens || 0) })} />
                                  <Chip
                                    label={t("cost.cacheRead", { v: formatTokens(req().cacheReadTokens || 0) })}
                                    tone={(req().cacheReadTokens || 0) > 0 ? "success" : "default"}
                                  />
                                  <Chip label={t("cost.cacheWriteValue", { v: formatTokens(req().cacheWriteTokens || 0) })} />
                                  <If when={(req().reasoningTokens || 0) > 0}>
                                    <Chip label={t("chat.thinkingLevel", { v: formatTokens(req().reasoningTokens || 0) })} />
                                  </If>
                                  <If when={req().firstTokenMs !== null}>
                                    <Chip label={t("cost.ttftLabel", { d: formatDuration(req().firstTokenMs || 0) })} />
                                  </If>
                                  <Chip label={t("common.toolsLabel", { n: req().toolCallCount ?? 0 })} />
                                  <If when={!!req().stopReason}>
                                    <Chip label={req().stopReason || ""} />
                                  </If>
                                </View>
                              </View>
                            )}
                          </Each>
                        </View>
                      </If>
                    </SwitchView></EntryView>
                  </If>
                </EntryView>
              )}
            </Each>
          </View>
        </If>
      </View>
    </SettingsPage>
  );
}
