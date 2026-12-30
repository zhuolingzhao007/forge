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

/** Right-hand side panel showing full details of the selected approval item, alongside Task/Project panels. */
export function ApprovalDetailPanel(props: { s: AppState; onClose: () => void }) {
  const s = props.s;
  return (
    <View
      class="flex-col border-l border-border bg-surface"
      style={{ width: 340, flexShrink: 0, minHeight: 0, minWidth: 0 }}
      testID="approval-detail-panel"
    >
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-2.5" style={{ flexShrink: 0 }}>
        <View class="text-accent">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="flex-1 text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
          审批详情
        </Text>
        <Btn variant="icon-sm" onPress={props.onClose} accessibilityLabel="关闭审批详情面板" testID="approval-detail-close">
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
  const t = () => item().task;
  return (
    <View class="flex-col gap-3" style={{ minWidth: 0 }}>
      <If when={(item().kind === "task" || item().kind === "chat_plan") && !!t()}>
        <TaskDetail task={() => t()!} contextNote={() => item().contextNote || ""} />
      </If>
      <If when={item().kind === "chat_question"}>
        <Section title="提问内容">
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
  const t = () => props.task();
  const riskText = () => (t().risk === "high" ? "高" : t().risk === "medium" ? "中" : t().risk === "low" ? "低" : "");
  const contractsStr = () => (t().contracts && Object.keys(t().contracts!).length > 0 ? JSON.stringify(t().contracts, null, 2) : "");
  return (
    <View class="flex-col gap-3" style={{ minWidth: 0 }}>
      <View class="flex-row flex-wrap items-center gap-1.5">
        <Chip label={t().id} tone="accent" />
        <If when={riskText() !== ""}>
          <Chip label={"风险：" + riskText()} tone={t().risk === "high" ? "danger" : t().risk === "medium" ? "warning" : "default"} />
        </If>
        <If when={t().verifyLevel > 0}>
          <Chip label={`验证要求 L${t().verifyLevel}`} />
        </If>
      </View>
      <If when={t().verifyLevel > 0}>
        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }} testID="approval-verify-level-note">
          {TASK_VERIFY_NOTE_SHORT}
        </Text>
      </If>
      <If when={props.contextNote() !== ""}>
        <View class="rounded-[8px] bg-surface-2 px-2.5 py-2">
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>{props.contextNote()}</Text>
        </View>
      </If>
      <Section title="任务内容">
        <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 20 }}>{t().objective}</Text>
      </Section>
      <If when={t().writeScope.length > 0}>
        <Section title="允许修改的文件（写范围）">
          <View class="flex-row flex-wrap gap-1.5">
            <Each of={t().writeScope} key={(w) => w}>
              {(w) => (
                <View class="rounded-[5px] border border-border bg-surface-2 px-2 py-1">
                  <Text class="font-mono text-[11px] text-accent">{w()}</Text>
                </View>
              )}
            </Each>
          </View>
        </Section>
      </If>
      <If when={t().readScope.length > 0}>
        <Section title="允许读取的范围">
          <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>{t().readScope.join("\n")}</Text>
        </Section>
      </If>
      <If when={t().dependsOn.length > 0}>
        <Section title="前置依赖">
          <Text class="text-[12px] text-foreground" style={{ lineHeight: 18 }}>{"需在 " + t().dependsOn.join("、") + " 完成后执行"}</Text>
        </Section>
      </If>
      <If when={contractsStr() !== ""}>
        <Section title="接口与契约约定">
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
        <Chip label={item().tool || item().inboxKind || "操作"} tone="warning" />
      </View>
      <If when={!!item().path && item().path !== "."}>
        <Section title="目标文件 / 位置">
          <Text class="font-mono text-[12px] text-accent" style={{ lineHeight: 18 }}>{item().path || ""}</Text>
        </Section>
      </If>
      <If when={!!item().summary}>
        <Section title="操作摘要">
          <Text class="text-[12px] text-foreground" style={{ lineHeight: 19 }}>{item().summary || ""}</Text>
        </Section>
      </If>
      <If when={detail() !== "" && isDiff()}>
        <Section title="完整改动预览（Diff）">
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
        <Section title="完整详情">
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
