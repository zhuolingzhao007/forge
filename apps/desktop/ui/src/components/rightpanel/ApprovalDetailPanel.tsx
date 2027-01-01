import { Scroll, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { ReviewItem } from "../../lib/approvalReview";
import { diffLineClass, parseDiffLines } from "../../lib/diff";
import { Btn, Chip } from "../../ui/primitives";
import { TASK_VERIFY_NOTE_SHORT } from "../../lib/teamConcepts";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { t } from "../../i18n";

/** Right-hand side panel showing full details of the selected approval item, alongside Task/Project panels. */
export function ApprovalDetailPanel(props: { s: AppState; onClose: () => void }) {
  const s = props.s;
  return (
    <View
      class="flex-col border-l border-border bg-surface max-w-full max-[1100px]:hidden"
      style={{ width: 328, flexShrink: 0, minHeight: 0, minWidth: 0 }}
      testID="approval-detail-panel"
    >
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-2.5" style={{ flexShrink: 0 }}>
        <View class="text-accent">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="flex-1 text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
          {t("mission.approvalDetails")}
        </Text>
        <Btn variant="icon-sm" onPress={props.onClose} accessibilityLabel={t("action.closeApprovalPanel")} testID="approval-detail-close">
          <Icon name="x" size={13} />
        </Btn>
      </View>
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <SwitchView identity={s.approvalDetailItem()?.key ?? "empty"} preset={DETAIL_IN} class="flex-col p-3.5 gap-3" style={{ minWidth: 0 }}>
          <If when={s.approvalDetailItem() !== null}>
            <ApprovalItemContent item={() => s.approvalDetailItem()!} />
          </If>
        </SwitchView>
      </Scroll>
    </View>
  );
}

function ApprovalItemContent(props: { item: () => ReviewItem }) {
  const item = () => props.item();
  const task = () => item().task;
  return (
    <View class="flex-col gap-3" style={{ minWidth: 0 }}>
      <If when={(item().kind === "task" || item().kind === "chat_plan") && !!task()}>
        <TaskDetail task={() => task()!} contextNote={() => item().contextNote || ""} />
      </If>
      <If when={item().kind === "chat_question"}>
        <Section title={t("chat.questionContent")}>
          <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 20 }}>{item().shortTitle}</Text>
        </Section>
      </If>
      <If when={item().kind === "inbox" || item().kind === "chat_tool"}>
        <ToolOrInboxDetail item={item} />
      </If>
    </View>
  );
}

function TaskDetail(props: { task: () => NonNullable<ReviewItem["task"]>; contextNote: () => string }) {
  const task = () => props.task();
  const riskText = () => (task().risk === "high" ? t("common.high") : task().risk === "medium" ? t("common.medium") : task().risk === "low" ? t("common.low") : "");
  const contractsStr = () => (task().contracts && Object.keys(task().contracts!).length > 0 ? JSON.stringify(task().contracts, null, 2) : "");
  return (
    <View class="flex-col gap-3" style={{ minWidth: 0 }}>
      <View class="flex-row flex-wrap items-center gap-1.5">
        <Chip label={task().id} tone="accent" />
        <If when={riskText() !== ""}>
          <Chip label={t("common.riskLabel", { risk: riskText() })} tone={task().risk === "high" ? "danger" : task().risk === "medium" ? "warning" : "default"} />
        </If>
        <If when={task().verifyLevel > 0}>
          <Chip label={t("verify.requiredLevel", { level: task().verifyLevel })} />
        </If>
      </View>
      <If when={task().verifyLevel > 0}>
        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }} testID="approval-verify-level-note">
          {t(TASK_VERIFY_NOTE_SHORT)}
        </Text>
      </If>
      <If when={props.contextNote() !== ""}>
        <View class="rounded-[8px] bg-surface-2 px-2.5 py-2">
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>{props.contextNote()}</Text>
        </View>
      </If>
      <Section title={t("mission.taskDetails")}>
        <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 20 }}>{task().objective}</Text>
      </Section>
      <If when={task().writeScope.length > 0}>
        <Section title={t("mission.writableFilesLabel")}>
          <View class="flex-row flex-wrap gap-1.5">
            <Each of={task().writeScope} key={(w) => w}>
              {(w) => (
                <View class="rounded-[5px] border border-border bg-surface-2 px-2 py-1">
                  <Text class="font-mono text-[11px] text-accent">{w()}</Text>
                </View>
              )}
            </Each>
          </View>
        </Section>
      </If>
      <If when={task().readScope.length > 0}>
        <Section title={t("settings.readScopeLabel")}>
          <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>{task().readScope.join("\n")}</Text>
        </Section>
      </If>
      <If when={task().dependsOn.length > 0}>
        <Section title={t("common.dependencies")}>
          <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>{t("mission.dependsOnLabel", { deps: task().dependsOn.join("、") })}</Text>
        </Section>
      </If>
      <If when={contractsStr() !== ""}>
        <Section title={t("project.interfacesContractsLabel")}>
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="font-mono text-[11px] text-foreground" style={{ lineHeight: 17 }}>{contractsStr()}</Text>
          </View>
        </Section>
      </If>
    </View>
  );
}

function ToolOrInboxDetail(props: { item: () => ReviewItem }) {
  const item = () => props.item();
  const detail = () => item().detail || "";
  const isDiff = () => detail().includes("@@") || detail().startsWith("--- ");
  return (
    <View class="flex-col gap-3" style={{ minWidth: 0 }}>
      <View class="flex-row flex-wrap items-center gap-1.5">
        <Chip label={item().tool || item().inboxKind || t("common.actions")} tone="warning" />
      </View>
      <If when={!!item().path && item().path !== "."}>
        <Section title={t("skills.targetFileLocation")}>
          <Text class="font-mono text-[12px] text-accent" style={{ lineHeight: 18 }}>{item().path || ""}</Text>
        </Section>
      </If>
      <If when={!!item().summary}>
        <Section title={t("common.actionSummary")}>
          <Text class="text-[12px] text-foreground" style={{ lineHeight: 19 }}>{item().summary || ""}</Text>
        </Section>
      </If>
      <If when={detail() !== "" && isDiff()}>
        <Section title={t("git.fullDiffPreview")}>
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Each of={parseDiffLines(detail())} key="index">
              {(line) => (
                <Text class={"font-mono text-[11px] " + diffLineClass(line().kind)} style={{ lineHeight: 17 }}>
                  {line().text}
                </Text>
              )}
            </Each>
          </View>
        </Section>
      </If>
      <If when={detail() !== "" && !isDiff()}>
        <Section title={t("common.fullDetails")}>
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="font-mono text-[11px] text-foreground" style={{ lineHeight: 18 }}>{detail()}</Text>
          </View>
        </Section>
      </If>
    </View>
  );
}

function Section(props: { title: string; children?: JSX.Element }) {
  return (
    <View class="flex-col gap-1.5" style={{ minWidth: 0 }}>
      <Text class="text-[11px] text-faint" style={{ fontWeight: 650 }}>{props.title}</Text>
      {props.children}
    </View>
  );
}
