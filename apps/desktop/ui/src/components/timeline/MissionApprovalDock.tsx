import { Text, View, signal } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { MissionDetail } from "../../types";
import { gateNameLabel } from "../../ui/format";
import { Btn, inputClass } from "../../ui/primitives";

/** Docked directly above the composer in normal layout flow (never covers the input). */
export function MissionApprovalDock(props: {
  mission: () => MissionDetail;
  onDecideInbox: (inboxId: string, pass: boolean, feedback?: string) => void;
  onAnswerPlanChange: (proposalId: string, approved: boolean, feedback?: string) => void;
  onSetConfirmMode: (mode: "auto" | "key" | "strict") => void;
  onFocusInput: (prefix?: string) => void;
}) {
  const feedback = signal("");
  const openPlanInbox = () =>
    props.mission().inbox.find(
      (i) =>
        i.status === "open" &&
        i.kind === "approval" &&
        !!(i.payload as Record<string, unknown>)?.gateId &&
        (i.payload as Record<string, unknown>)?.name === "plan_approval",
    );
  const openAnyInbox = () =>
    props.mission().inbox.filter(
      (i) =>
        i.status === "open" &&
        (i.kind === "tool_approval" ||
          i.kind === "plan_change" ||
          (!!(i.payload as Record<string, unknown>)?.gateId &&
            props.mission().gates.some((g) => g.id === (i.payload as Record<string, unknown>).gateId && g.status === "waiting_human"))),
    );
  const planTasks = () => {
    const pi = openPlanInbox();
    return props.mission().tasks
      .filter((t) => !["stale", "superseded", "merged"].includes(t.status))
      .slice(0, 5);
  };
  const totalPlanCount = () =>
    props.mission().tasks.filter((t) => !["stale", "superseded", "merged"].includes(t.status)).length;

  return (
    <View class="flex-col gap-2" style={{ flexShrink: 0 }}>
      <If when={openPlanInbox() !== undefined}>
        <View class="rounded-[12px] border border-primary bg-surface overflow-hidden">
          <View class="flex-row items-center gap-2 px-3.5 py-2.5 border-b border-border bg-accent-weak">
            <View class="text-accent">
              <Icon name="list" size={14} />
            </View>
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>计划待确认</Text>
            <Text class="text-[11px] text-muted-foreground flex-1">
              {totalPlanCount()} 个任务 · 批准后自动执行到交付
            </Text>
          </View>
          <View class="flex-col gap-2.5 px-3.5 py-3">
            <View class="flex-col gap-1.5">
              <Each of={planTasks()} key={(t) => t.id}>
                {(t) => (
                  <View class="flex-row items-center gap-2 rounded-[7px] bg-surface-2 px-2.5 py-1.5">
                    <Text class="font-mono text-[11px] text-muted-foreground" style={{ width: 22 }}>{t().id}</Text>
                    <Text class="text-[12px] text-foreground flex-1 truncate" style={{ minWidth: 0 }}>
                      {t().card.objective}
                    </Text>
                    <Text class="font-mono text-[10.5px] text-accent" style={{ flexShrink: 0 }}>
                      {t().card.writeScope.join(", ")}
                    </Text>
                  </View>
                )}
              </Each>
            </View>
            <View class="flex-row items-center gap-2 flex-wrap">
              <Btn
                variant="primary"
                onPress={() => {
                  const item = openPlanInbox();
                  if (item) props.onDecideInbox(item.id, true);
                }}
                testID="mission-plan-approve"
              >
                <Icon name="check" size={12} />
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>批准并开始执行</Text>
              </Btn>
              <Btn variant="pill" onPress={() => props.onFocusInput()} testID="mission-plan-revise-focus">
                <Text class="text-[12px] text-foreground">在下方输入修改意见</Text>
              </Btn>
              <Btn variant="pill" onPress={() => props.onSetConfirmMode("auto")} testID="mission-plan-auto">
                <Text class="text-[11.5px] text-muted-foreground">全自动，以后不再确认</Text>
              </Btn>
            </View>
            <Text class="text-[11px] text-muted-foreground">
              想改计划？直接在下方输入框输入「不用写 README」等意见发送即可；输入「批准 / 开始」直接执行。
            </Text>
          </View>
        </View>
      </If>

      <Each of={openAnyInbox().filter((i) => i.id !== openPlanInbox()?.id)} key={(i) => i.id}>
        {(item) => {
          const p = () => (item().payload || {}) as Record<string, unknown>;
          const isTool = () => item().kind === "tool_approval";
          const isChange = () => item().kind === "plan_change" || !!p().proposalId;
          return (
            <View class="rounded-[12px] border border-warning bg-surface overflow-hidden">
              <View class="flex-row items-center gap-2 px-3.5 py-2.5 border-b border-border bg-warning-weak">
                <View class="text-warning">
                  <Icon name="shield-check" size={14} />
                </View>
                <Text class="text-[12.5px] text-foreground flex-1" style={{ fontWeight: 600 }}>
                  {isTool() ? "成员请求操作权限" : isChange() ? "计划调整待确认" : "需要你确认"}
                </Text>
              </View>
              <View class="flex-col gap-2.5 px-3.5 py-3">
                <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 19 }}>
                  {inboxText(item())}
                </Text>
                <If when={!isTool()}>
                  <Input
                    value={feedback()}
                    onChange={(e) => feedback.set(e.value)}
                    placeholder="拒绝原因或修改建议（可选）…"
                    accessibilityLabel="审批反馈意见"
                    class={inputClass}
                    style={{ height: 30, fontSize: 12 }}
                    testID={"mission-inbox-feedback-" + item().id}
                  />
                </If>
                <View class="flex-row items-center gap-2">
                  <Btn
                    variant="primary"
                    onPress={() => {
                      if (isChange()) props.onAnswerPlanChange(String(p().proposalId || ""), true);
                      else props.onDecideInbox(item().id, true);
                    }}
                    testID={"inbox-pass-" + item().id}
                  >
                    <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>批准</Text>
                  </Btn>
                  <Btn
                    onPress={() => {
                      const fb = feedback().trim();
                      feedback.set("");
                      if (isChange()) props.onAnswerPlanChange(String(p().proposalId || ""), false, fb);
                      else props.onDecideInbox(item().id, false, fb);
                    }}
                    testID={"inbox-fail-" + item().id}
                  >
                    <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
                      {isTool() ? "拒绝" : "拒绝并按意见调整"}
                    </Text>
                  </Btn>
                  <If when={item().kind === "tool_approval"}>
                    <Btn variant="pill" onPress={() => props.onSetConfirmMode("auto")} testID={"inbox-auto-" + item().id}>
                      <Text class="text-[11px] text-muted-foreground">本任务后续自动允许</Text>
                    </Btn>
                  </If>
                </View>
              </View>
            </View>
          );
        }}
      </Each>
    </View>
  );
}

function inboxText(item: { kind: string; payload: unknown }): string {
  const p = (item.payload || {}) as Record<string, unknown>;
  if (typeof p.tool === "string") {
    const path = typeof p.path === "string" && p.path ? ` ${p.path}` : "";
    const s = typeof p.summary === "string" && p.summary ? ` — ${p.summary}` : "";
    return `${p.tool}${path}${s}`;
  }
  if (typeof p.reason === "string" && p.reason) return p.reason;
  if (typeof p.name === "string") return gateNameLabel(p.name);
  return "有一个待确认事项需要你的决定";
}
