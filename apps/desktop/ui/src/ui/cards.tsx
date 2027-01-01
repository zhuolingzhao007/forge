import { signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import { diffLineClass, parseDiffLines } from "../lib/diff";
import { diffStats } from "../lib/tools";
import type { ChangeItem, RunHunkState, RunStep, VerificationItem } from "../types";
import { formatDuration, outcomeLabel } from "./format";
import { Btn, Chip } from "./primitives";
import { Disclosure } from "./Disclosure";
import { AnimatedIcon, SwitchView } from "./MotionView";
import { COLOR_MOTION_CLASS } from "./motion";
import { t } from "../i18n";

/** Per-file change summary; every file can be opened to its complete diff. */
export function DiffCard(props: {
  turnId: () => string;
  changes: () => ChangeItem[];
  expanded: (key: string) => boolean | undefined;
  onExpandedChange: (key: string, value: boolean) => void;
  /** Restores the files touched by this run to their pre-run contents. */
  onUndo?: () => void;
  /** Restores a single file to its pre-run contents, keeping the other changes. */
  onUndoFile?: (path: string) => void;
  /** Canonical pre-run → current hunk review state for a file of this run. */
  hunkStateFor?: (path: string) => RunHunkState | undefined;
  onLoadHunks?: (path: string) => void;
  onRejectHunk?: (path: string, hunkIndex: number) => Promise<boolean>;
  /** Multi-step write history for this run (step 0 = before the run). */
  steps?: () => RunStep[];
  stepsLoading?: () => boolean;
  onLoadSteps?: () => void;
  onRollbackStep?: (step: number) => Promise<boolean>;
}) {
  const cardKey = () => props.turnId() + ":change";
  const fileKey = (path: string) => cardKey() + ":" + path;
  const open = () => !!props.expanded(cardKey());
  const isFileOpen = (path: string) => !!props.expanded(fileKey(path));
  const historyOpen = signal(false);
  const toggleHistory = () => {
    const next = !historyOpen();
    historyOpen.set(next);
    if (next && props.onLoadSteps) props.onLoadSteps();
  };
  const acceptedHunks = signal<Record<string, boolean>>({});
  const hunkKey = (path: string, index: number) => path + ":" + index;
  const isAccepted = (path: string, index: number) => !!acceptedHunks()[hunkKey(path, index)];
  const acceptHunk = (path: string, index: number) => {
    acceptedHunks.update((map) => ({ ...map, [hunkKey(path, index)]: true }));
  };
  const rejectHunk = async (path: string, index: number) => {
    if (!props.onRejectHunk) return;
    const ok = await props.onRejectHunk(path, index);
    if (!ok) return;
    acceptedHunks.update((map) => {
      const next: Record<string, boolean> = {};
      for (const key of Object.keys(map)) {
        const cut = key.lastIndexOf(":");
        if ((cut >= 0 ? key.slice(0, cut) : key) !== path) next[key] = map[key];
      }
      return next;
    });
  };
  const toggleFile = (path: string) => {
    const next = !isFileOpen(path);
    props.onExpandedChange(fileKey(path), next);
    if (next && props.onLoadHunks) props.onLoadHunks(path);
  };
  const totals = () =>
    props.changes().reduce(
      (acc, change) => {
        const stats = diffStats(change.diff);
        acc.add += stats.add;
        acc.del += stats.del;
        return acc;
      },
      { add: 0, del: 0 },
    );

  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View
        class={"flex-row items-center gap-2 px-3 py-[9px] " + COLOR_MOTION_CLASS + " hover:bg-surface-2"}
        role="button"
        accessibilityLabel={open() ? t("action.collapseChangedFiles") : t("action.expandChangedFiles")}
        onPress={() => props.onExpandedChange(cardKey(), !open())}
      >
        <View class="text-accent">
          <Icon name="square-pen" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{t("common.change")}</Text>
        <Chip label={t("common.fileCountFiles", { n: props.changes().length })} />
        <View class="flex-1" />
        <If when={totals().add > 0}>
          <Text class="font-mono text-[11.5px] text-success">+{totals().add}</Text>
        </If>
        <If when={totals().del > 0}>
          <Text class="font-mono text-[11.5px] text-danger">−{totals().del}</Text>
        </If>
        <Text class="text-[11.5px] text-muted-foreground">{open() ? t("action.collapse") : t("action.expand")}</Text>
        <View class={"text-muted-foreground transition-transform duration-200 ease-out motion-reduce:transition-none"} style={{ transform: [{ rotate: open() ? 180 : 0 }] }}>
          <Icon name="chevron-down" size={14} />
        </View>
      </View>

      <Disclosure open={open()}>
        <View class="flex-col border-t border-border">
          <If when={!!props.onUndo || !!props.onLoadSteps}>
            <View class="flex-row items-center gap-2 border-b border-border bg-surface-2 px-3 py-1.5">
              <Text class="text-[11px] text-muted-foreground flex-1">
                {t("git.undoRestoreHint")}
              </Text>
              <If when={!!props.onLoadSteps}>
                <Btn variant="pill" onPress={toggleHistory} testID="run-steps-toggle">
                  <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {historyOpen() ? t("action.hideStepHistory") : t("mission.stepHistory")}
                  </Text>
                </Btn>
              </If>
              <If when={!!props.onUndo}>
                <Btn variant="pill" onPress={() => props.onUndo && props.onUndo()} testID="undo-run">
                  <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.undoRunChanges")}</Text>
                </Btn>
              </If>
            </View>
          </If>
          <Disclosure open={historyOpen()}>
            <View class="flex-col gap-1 border-b border-border bg-surface px-3 py-2">
              <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>
                {t("chat.rollbackWarningDesc")}
              </Text>
              <If when={!!(props.stepsLoading && props.stepsLoading())}>
                <Text class="text-[11.5px] text-muted-foreground">{t("status.loadingSteps")}</Text>
              </If>
              <If when={!(props.stepsLoading && props.stepsLoading())}>
                <View class="flex-row items-center gap-2 rounded-[6px] border border-border bg-surface-2 px-2 py-1">
                  <Text class="font-mono text-[11px] text-foreground flex-1">{t("mission.beforeRunStep")}</Text>
                  <Btn
                    variant="pill"
                    onPress={() => void props.onRollbackStep?.(0)}
                    testID="rollback-step-0"
                  >
                    <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>{t("action.rollbackToStep")}</Text>
                  </Btn>
                </View>
                <Each of={props.steps ? props.steps() : []} key={(s) => String(s.step)}>
                  {(step) => (
                    <View class="flex-row items-center gap-2 rounded-[6px] border border-border bg-surface-2 px-2 py-1">
                      <Text class="font-mono text-[11px] text-faint" style={{ width: 48, flexShrink: 0 }}>
                        {t("mission.stepN", { n: step().step })}
                      </Text>
                      <Chip label={step().tool || step().existed ? t("action.editTitle") : t("action.new")} />
                      <Text class="font-mono text-[11px] text-foreground flex-1 truncate">{step().path}</Text>
                      <Btn
                        variant="pill"
                        onPress={() => void props.onRollbackStep?.(step().step)}
                        testID={"rollback-step-" + step().step}
                      >
                        <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>{t("action.rollbackToStep")}</Text>
                      </Btn>
                    </View>
                  )}
                </Each>
                <If when={(props.steps ? props.steps().length : 0) === 0}>
                  <Text class="text-[11.5px] text-muted-foreground">{t("mission.noStepRecords")}</Text>
                </If>
              </If>
            </View>
          </Disclosure>
          <Each of={props.changes()} key={(change) => change.path}>
            {(change) => {
              const c = () => change();
              const st = () => (props.hunkStateFor ? props.hunkStateFor(c().path) : undefined);
              const stats = () => diffStats(c().diff);
              return (
                <View class="flex-col border-b border-border">
                  <View
                    class={"flex-row items-center gap-2 px-3 py-[6px] " + COLOR_MOTION_CLASS + " hover:bg-surface-2"}
                    role="button"
                    accessibilityLabel={isFileOpen(c().path) ? t("action.collapse") : t("action.expand") + " " + t("common.file") + " " + c().path}
                    onPress={() => toggleFile(c().path)}
                  >
                    <View
                      class={
                        "items-center justify-center rounded-[4px] px-[5px] " +
                        (c().tool === "write_file" ? "bg-success-weak text-success" : "bg-accent-weak text-accent")
                      }
                      style={{ flexShrink: 0 }}
                    >
                      <Text
                        class={c().tool === "write_file" ? "text-success" : "text-accent"}
                        style={{ fontSize: 10, fontWeight: 650 }}
                      >
                        {c().tool === "write_file" ? "A" : "M"}
                      </Text>
                    </View>
                    <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate" style={{ minWidth: 0 }}>
                      {c().path}
                    </Text>
                    <Text class="font-mono text-[11px] text-success" style={{ flexShrink: 0 }}>
                      +{stats().add}
                    </Text>
                    <Text class="font-mono text-[11px] text-danger" style={{ flexShrink: 0 }}>
                      −{stats().del}
                    </Text>
                    <View class="text-faint transition-transform duration-200 ease-out motion-reduce:transition-none" style={{ flexShrink: 0, transform: [{ rotate: isFileOpen(c().path) ? 90 : 0 }] }}>
                      <Icon name="chevron-right" size={12} />
                    </View>
                  </View>

                  <Disclosure open={isFileOpen(c().path)}>
                    <View class="border-t border-border bg-surface-2 px-3 py-2">
                      <If when={!!props.onUndoFile}>
                        <View class="flex-row items-center justify-end pb-1.5">
                          <Btn
                            variant="pill"
                            onPress={() => props.onUndoFile && props.onUndoFile(c().path)}
                            testID={"undo-file:" + c().path}
                          >
                            <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>{t("git.undoFile")}</Text>
                          </Btn>
                        </View>
                      </If>
                      <If when={!!st()?.available}>
                        <View class="flex-col">
                          <If when={!!st()?.loading && (st()?.hunks.length || 0) === 0}>
                            <Text class="text-[11.5px] text-muted-foreground">{t("git.computingDiffs")}</Text>
                          </If>
                          <If when={!!st()?.available && !st()?.loading && (st()?.hunks.length || 0) === 0}>
                            <Text class="text-[11.5px] text-muted-foreground">{t("git.noDiffContent")}</Text>
                          </If>
                          <Each of={st()?.hunks || []} key={(h) => String(h.index)}>
                            {(hunk) => {
                              const h = () => hunk();
                              return (
                                <View class="flex-col mb-2 rounded-[7px] border border-border bg-surface overflow-hidden">
                                  <View class="flex-row items-center gap-1.5 border-b border-border bg-surface-2 px-2 py-1">
                                    <Text class="font-mono text-[10.5px] text-accent flex-1 truncate">{h().header}</Text>
                                    <If when={isAccepted(c().path, h().index)}>
                                      <Chip label={t("status.accepted")} tone="success" />
                                    </If>
                                    <If when={!isAccepted(c().path, h().index)}>
                                      <Btn
                                        variant="pill"
                                        disabled={!!st()?.loading}
                                        onPress={() => acceptHunk(c().path, h().index)}
                                        testID={"hunk-accept:" + c().path + ":" + h().index}
                                      >
                                        <Text class="text-[11px] text-success" style={{ fontWeight: 550 }}>{t("action.accept")}</Text>
                                      </Btn>
                                      <Btn
                                        variant="pill"
                                        disabled={!!st()?.loading}
                                        onPress={() => void rejectHunk(c().path, h().index)}
                                        testID={"hunk-reject:" + c().path + ":" + h().index}
                                      >
                                        <Text class="text-[11px] text-danger" style={{ fontWeight: 550 }}>{t("action.reject")}</Text>
                                      </Btn>
                                    </If>
                                  </View>
                                  <View class="px-2 py-1.5">
                                    <Each of={parseDiffLines(h().text)} key="index">
                                      {(line) => (
                                        <Text
                                          class={"font-mono text-[11px] " + diffLineClass(line().kind)}
                                          style={{ lineHeight: 17 }}
                                        >
                                          {line().text}
                                        </Text>
                                      )}
                                    </Each>
                                  </View>
                                </View>
                              );
                            }}
                          </Each>
                        </View>
                      </If>
                      <If when={!st()?.available}>
                        <If when={!!st()?.error}>
                          <Text class="text-[10.5px] text-faint pb-1">{t("git.hunkReviewUnavailable")}</Text>
                        </If>
                        <If when={c().diff !== ""}>
                          <Each of={parseDiffLines(c().diff)} key="index">
                            {(line) => (
                              <Text
                                class={"font-mono text-[11px] " + diffLineClass(line().kind)}
                                style={{ lineHeight: 17 }}
                              >
                                {line().text}
                              </Text>
                            )}
                          </Each>
                        </If>
                        <If when={c().diff === ""}>
                          <Text class="text-[11.5px] text-muted-foreground">{t("git.noDiffContent")}</Text>
                        </If>
                      </If>
                    </View>
                  </Disclosure>
                </View>
              );
            }}
          </Each>
        </View>
      </Disclosure>
    </View>
  );
}

export function VerificationCard(props: { item: () => VerificationItem; actions?: JSX.Element }) {
  const checks = () => props.item().result?.checks ?? [];
  const missing = () => props.item().result?.missing_checks ?? [];
  const tone = () => {
    if (props.item().outcome === "passed") return "success";
    if (props.item().outcome === "failed") return "danger";
    return "warning";
  };
  const icon = () => {
    if (props.item().outcome === "passed") return "circle-check";
    if (props.item().outcome === "failed") return "circle-alert";
    return "clock";
  };
  const colorCls = () => {
    if (tone() === "success") return "text-success";
    if (tone() === "danger") return "text-danger";
    return "text-warning";
  };
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <AnimatedIcon class={colorCls() + " " + COLOR_MOTION_CLASS} identity={props.item().outcome} name={icon()} size={14} />
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
          {props.item().level || "L2"} {t("verify.title")}{outcomeLabel(props.item().outcome)}
        </Text>
        <View class="flex-1" />
        <Text class="text-[11px] text-muted-foreground">
          {props.item().result ? formatDuration(props.item().result?.duration_ms || 0) : ""}
        </Text>
        {props.actions}
      </View>
      <View class="flex-col gap-[2px] px-3 py-2.5">
        <Each of={checks()} key={(c) => c.check_id}>
          {(check) => (
            <View class="flex-row items-center justify-between py-[3px] gap-2">
              <Text class="text-[12px] text-muted-foreground flex-1 truncate">
                {check().kind} · {check().check_id}
              </Text>
              <SwitchView identity={check().outcome}>
                <Text
                  class={"text-[12px] " + (check().outcome === "passed" ? "text-success" : check().outcome === "failed" ? "text-danger" : "text-warning")}
                  style={{ fontWeight: 550 }}
                >
                  {outcomeLabel(check().outcome)} · {formatDuration(check().duration_ms)}
                </Text>
              </SwitchView>
            </View>
          )}
        </Each>
        <If when={checks().length === 0}>
          <Text class="text-[12px] text-muted-foreground">{props.item().result ? t("verify.noCommands") : t("verify.detailsUnavailable")}</Text>
        </If>
        <If when={missing().length > 0}>
          <View class="flex-row justify-between py-[3px] gap-2">
            <Text class="text-[12px] text-muted-foreground">{t("status.notRunLabel")}</Text>
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
              {missing().join(", ")}
            </Text>
          </View>
        </If>
        <If when={!!props.actions}>
          <Text class="text-[11px] text-muted-foreground pt-1">{t("verify.workspaceScopeNote")}</Text>
        </If>
      </View>
    </View>
  );
}
