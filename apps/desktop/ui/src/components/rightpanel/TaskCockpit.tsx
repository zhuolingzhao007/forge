import { computed, effect, Text, View } from "nsh";
import { Icon } from "ui-native";
import { isNewFileDiff } from "../../lib/diff";
import { mergeChanges, uiToolsFromCalls } from "../../lib/turns";
import type { AppState } from "../../store";
import { formatCost, formatDuration, formatTokens, outcomeLabel, statusLabel, statusTone } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { PanelSection, RightPanel } from "./RightPanel";
import { buildInspectorModel, type AcceptanceItem, type AttentionItem, type FileRow } from "./presenter";
import { ProjectTree } from "./ProjectTree";
import { ApprovalDetailPanel } from "./ApprovalDetailPanel";
import { SwitchView } from "../../ui/MotionView";
import { COLOR_MOTION_CLASS, DETAIL_IN } from "../../ui/motion";
import { t, msgKey, type MessageKey } from "../../i18n";

function FileRowView(props: { file: () => FileRow; selected: () => boolean; onPress: () => void }) {
  return (
    <View
      class={
        "flex-row items-center gap-[7px] rounded-[6px] px-1.5 py-[5px] " + COLOR_MOTION_CLASS + " " +
        (props.selected() ? "bg-accent-weak" : "hover:bg-surface-2")
      }
      role="button"
      accessibilityLabel={t("action.viewFileNamed", { path: props.file().path })}
      onPress={props.onPress}
    >
      <View
        class={
          "rounded-[4px] px-[5px] py-[1px] " +
          (props.file().tool === "write_file" ? "bg-success-weak" : "bg-accent-weak")
        }
      >
        <Text
          class={props.file().tool === "write_file" ? "text-success" : "text-accent"}
          style={{ fontSize: 10, fontWeight: 550 }}
        >
          {props.file().tool === "write_file" ? "A" : "M"}
        </Text>
      </View>
      <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{props.file().path}</Text>
      <If when={props.file().add > 0 || props.file().del > 0}>
        <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
          <Text class="font-mono text-[10.5px] text-success">+{props.file().add}</Text>
          <Text class="font-mono text-[10.5px] text-danger">−{props.file().del}</Text>
        </View>
      </If>
    </View>
  );
}

function CriterionRow(props: { item: () => AcceptanceItem }) {
  const state = () => props.item().state;
  return (
    <View class="flex-row items-start gap-2">
      <View
        class={
          "items-center justify-center rounded-full " +
          (state() === "done"
            ? "bg-success border border-success"
            : state() === "fail"
              ? "bg-danger border border-danger"
              : state() === "active"
                ? "bg-accent-weak border border-primary"
                : "border-[1.5px] border-border-strong")
        }
        style={{ width: 16, height: 16, flexShrink: 0, marginTop: 1 }}
      >
        <If when={state() === "done"}>
          <View class="text-primary-foreground"><Icon name="check" size={10} /></View>
        </If>
        <If when={state() === "fail"}>
          <View class="text-primary-foreground"><Icon name="x" size={10} /></View>
        </If>
        <If when={state() === "active"}>
          <View class="rounded-full bg-primary" style={{ width: 6, height: 6 }} />
        </If>
      </View>
      <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
        <Text class="text-[11px] text-faint font-mono">{props.item().id}</Text>
        <Text
          class={
            "text-[12px] " +
            (state() === "pending" ? "text-faint" : state() === "fail" ? "text-danger" : "text-foreground")
          }
          style={{ lineHeight: 17.5 }}
        >
          {props.item().description}
        </Text>
      </View>
    </View>
  );
}

function AttentionRow(props: { item: () => AttentionItem; onResume: () => void }) {
  const item = () => props.item();
  const tone = () => (item().kind === "verification_failed" ? "text-danger" : "text-warning");
  // presenter.ts keeps raw Chinese labels for its unit-tested view model; localize them at render time.
  const label = () => {
    const it = item();
    switch (it.kind) {
      case "approval":
        return t("status.approvalPendingTarget", { target: it.label.replace(/^等待审批：/, "") });
      case "question":
        return t("status.waitingAnswer");
      case "plan":
        return t("status.planAwaitingApprovalTitle");
      case "interrupted":
        return t("status.lastRunInterrupted");
      case "verification_failed":
        return t("verify.failedAtLevel", { level: it.label.replace(/^验证未通过（|）$/g, "") });
      case "failed_tools": {
        const m = it.label.match(/^(\d+)/);
        return t("chat.toolCallsFailed", { count: m ? Number(m[1]) : 0 });
      }
      case "unverified": {
        const m = it.label.match(/(\d+)/);
        return t("git.unverifiedChanges", { count: m ? Number(m[1]) : 0 });
      }
    }
  };
  return (
    <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
      <View class="flex-row items-start gap-2">
        <View class={tone() + " pt-[1px]"} style={{ flexShrink: 0 }}>
          <Icon name="circle-alert" size={13} />
        </View>
        <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 550, lineHeight: 17 }}>
            {label()}
          </Text>
          <If when={!!item().detail}>
            <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>
              {item().kind === "interrupted" ? t("mission.canResumeHint") : item().detail || ""}
            </Text>
          </If>
        </View>
        <If when={item().kind === "interrupted"}>
          <Btn variant="pill" onPress={props.onResume} testID="cockpit-resume">
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.resumeTask")}</Text>
          </Btn>
        </If>
      </View>
    </View>
  );
}

/**
 * Right panel for chat and team pages: task state, what needs attention,
 * acceptance criteria, changed files and a one-line total. Tabs switch to the
 * project file tree.
 */
export function TaskCockpit(props: { state: AppState }) {
  const s = props.state;
  const model = computed(() =>
    buildInspectorModel({
      live: s.live(),
      busy: s.busy(),
      selectedRun: s.selectedRun(),
      runMeta: s.runMeta(),
      turns: s.turns(),
      report: s.report(),
      verification: s.verification(),
      files: s.files(),
      usage: s.usage(),
      plan: s.plan(),
    }),
  );
  const hasTask = () =>
    s.turns().length > 0 ||
    s.selectedRun() !== null ||
    s.busy() ||
    s.live() !== null ||
    s.runMeta() !== null;

  /** Default tab follows the state until the person picks a tab explicitly. */
  const effectiveTab = () => {
    if (s.inspectorTabChosen()) return s.inspectorTab();
    if (hasTask()) return "overview";
    return s.project() !== null ? "tree" : "overview";
  };

  effect(() => {
    // projectTreeError guards the retry loop: loadProjectTree resets busy on
    // failure, which would otherwise re-trigger this effect forever.
    if (effectiveTab() === "tree" && s.project() !== null && s.projectTree() === null && !s.projectTreeBusy() && !s.projectTreeError()) {
      const timer = setTimeout(() => void s.loadProjectTree(), 0);
      return () => clearTimeout(timer);
    }
  });

  const tabs = () => {
    const list: { id: string; label: string; testID: string; icon?: string }[] = [
      { id: "overview", label: t("common.task"), testID: "inspector-tab-overview" },
      { id: "tree", label: t("project.filesTitle"), icon: "folder", testID: "inspector-tab-tree" },
    ];
    if (s.approvalDetailOpen() || s.inspectorTab() === "approval") {
      list.push({ id: "approval", label: t("common.approval"), testID: "inspector-tab-approval" });
    }
    return list;
  };
  const page = () => "chat";
  const runIdForCost = () => s.selectedRun() || s.currentRun() || null;
  const totalsLine = () => {
    const parts: string[] = [];
    if (model().roundCount > 0) parts.push(t("chat.turnCount", { count: model().roundCount }));
    parts.push(t("chat.toolCallCount", { count: model().toolCount }));
    parts.push(`${formatTokens(model().tokenCount)} tokens`);
    if (model().costUsd > 0) parts.push(formatCost(model().costUsd));
    if (model().durationMs > 0) parts.push(formatDuration(model().durationMs));
    return parts.join(" · ");
  };
  const verificationTone = () => {
    const outcome = model().verificationOutcome;
    if (outcome === "passed") return "success" as const;
    if (outcome === "failed" || outcome === "blocked") return "danger" as const;
    return "default" as const;
  };

  return (
    <RightPanel
      testID="right-panel-task"
      tabs={tabs()}
      activeTab={() => effectiveTab()}
      onTab={(id) => {
        if (id === "overview" || id === "tree" || id === "approval") s.selectInspectorTab(id as "overview" | "tree" | "approval");
      }}
      onClose={() => s.toggleRightPanel(page())}
      closeTestID="right-panel-close"
      scrollable={effectiveTab() !== "approval"}
    >
      <If when={effectiveTab() === "approval"}>
        <ApprovalDetailPanel
          s={s}
          onClose={() => {
            s.approvalSideDismissed.set(true);
            s.approvalDetailOpen.set(false);
            s.selectInspectorTab("overview");
          }}
        />
      </If>
      <If when={effectiveTab() !== "approval" && effectiveTab() === "overview"}>
        <View class="flex-col">
          <If when={!model().hasRun}>
            <View class="flex-col items-center gap-2 px-4 py-8">
              <View class="text-faint"><Icon name="list" size={24} /></View>
              <Text class="text-[12px] text-muted-foreground text-center" style={{ lineHeight: 19 }}>
                {t("mission.taskPanelHint")}
              </Text>
              <If when={s.project() !== null}>
                <Btn variant="pill" onPress={() => s.selectInspectorTab("tree")} testID="cockpit-open-tree">
                  <Text class="text-[11.5px]">{t("action.viewProjectFiles")}</Text>
                </Btn>
              </If>
            </View>
          </If>

          <If when={model().hasRun}>
            <View class="flex-col gap-1 border-b border-border px-3.5 py-3">
              <View class="flex-row items-center gap-1.5">
                <SwitchView identity={model().status} preset={DETAIL_IN}><Chip label={statusLabel(model().status)} tone={statusTone(model().status)} /></SwitchView>
                <If when={model().roundCount > 0}>
                  <Text class="text-[11px] text-faint">{t("chat.turnCount", { count: model().roundCount })}</Text>
                </If>
                <View style={{ flex: 1 }} />
                <If when={model().verificationOutcome !== null}>
                  <Chip
                    label={t("verify.outcomeLabel", { outcome: outcomeLabel(model().verificationOutcome || "") })}
                    tone={verificationTone()}
                  />
                </If>
              </View>
              <If when={model().title !== ""}>
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550, lineHeight: 18 }}>
                  {model().title}
                </Text>
              </If>
            </View>

            <If when={model().attention.length > 0}>
              <PanelSection title={t("status.needsAttention")} extra={() => String(model().attention.length)}>
                <View class="flex-col gap-1.5">
                  <Each of={model().attention} key={(item) => item.kind + ":" + item.label}>
                    {(item) => (
                      <AttentionRow item={() => item()} onResume={() => void s.resumeInterrupted()} />
                    )}
                  </Each>
                </View>
              </PanelSection>
            </If>

            <If when={model().criteria.length > 0}>
              <PanelSection
                title={t("mission.planAndAcceptance")}
                extra={() => `${model().criteria.filter((c) => c.state === "done").length}/${model().criteria.length}`}
              >
                <View class="flex-col gap-2">
                  <Each of={model().criteria} key={(item) => item.id}>
                    {(item) => <CriterionRow item={() => item()} />}
                  </Each>
                </View>
              </PanelSection>
            </If>

            <PanelSection title={t("git.changedFilesTitle")} extra={() => (model().fileCount > 0 ? t("common.countUnit", { count: model().fileCount }) : "")}>
              <If when={model().files.length === 0}>
                <Text class="text-[12px] text-muted-foreground">{t("git.noChanges")}</Text>
              </If>
              <Each of={model().files} key={(f) => f.path}>
                {(f) => (
                  <FileRowView
                    file={() => f()}
                    selected={() => s.reviewPath() === f().path}
                    onPress={() => void s.openFileReview(f().path)}
                  />
                )}
              </Each>
            </PanelSection>

            <PanelSection title={t("mission.taskTotals")}>
              <View class="flex-row items-center gap-2">
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate" style={{ lineHeight: 17 }}>
                  {totalsLine()}
                </Text>
                <Btn
                  variant="pill"
                  onPress={() => s.openCostRun(runIdForCost())}
                  testID="cockpit-open-cost"
                >
                  <Text class="text-[11px]">{t("cost.costBreakdown")}</Text>
                </Btn>
              </View>
            </PanelSection>
          </If>
        </View>
      </If>

      <If when={effectiveTab() === "tree"}>
        <ProjectTree s={s} files={() => model().files} />
      </If>
    </RightPanel>
  );
}
