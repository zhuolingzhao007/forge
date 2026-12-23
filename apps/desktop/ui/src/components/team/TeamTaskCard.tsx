import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { PendingQuestion, TeamTaskState } from "../../types";
import { depTone, formatDuration, formatTokens, teamTaskLabel, teamTaskTone, toolIcon } from "../../ui/format";
import { ActivityDots } from "../../ui/activity";
import { MarkdownText } from "../../ui/markdown";
import { Chip } from "../../ui/primitives";
import { TeamApprovalCard } from "./TeamApprovalCard";
import { QuestionCard } from "../chat/QuestionCard";

/** 单个团队任务卡片：状态、依赖、工具调用、审批与输出。 */
export function TeamTaskCard(props: {
  s: AppState;
  task: () => TeamTaskState;
  allTasks: () => TeamTaskState[];
  collapsed: () => boolean;
  onToggle: () => void;
}) {
  const t = () => props.task();
  const pending = () => t().pendingApprovals || [];
  const status = () => {
    if (t().status === "succeeded" || t().status === "failed") return t().status;
    if (t().pendingQuestion) return "waiting_question";
    if (pending().length > 0) return "waiting_approval";
    return t().status;
  };
  const active = () => {
    const st = status();
    return st === "running" || st === "verifying" || st === "waiting_approval" || st === "waiting_question";
  };
  const displayText = () => t().text || t().summary || "";
  const depStatus = (dep: string) => {
    const found = (props.allTasks() || []).find((x) => x.localId === dep);
    return found ? found.status : undefined;
  };
  const glyphCls = () => {
    const st = status();
    if (st === "succeeded") return "bg-success border border-success text-primary-foreground";
    if (st === "failed") return "bg-danger border border-danger text-primary-foreground";
    if (st === "running" || st === "verifying") return "bg-accent-weak border border-primary text-primary";
    if (st === "waiting_approval" || st === "waiting_question" || st === "blocked") return "bg-warning-weak border border-warning text-warning";
    if (st === "cancelled") return "bg-surface-2 border border-border-strong text-muted-foreground";
    return "border border-border-strong text-muted-foreground";
  };
  return (
    <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
      <View
        class="flex-row items-center gap-2 px-3.5 py-3 transition duration-150 hover:bg-surface-2"
        role="button"
        accessibilityLabel={`任务 ${t().localId}`}
        onPress={() => props.onToggle()}
      >
        <View class={glyphCls() + " items-center justify-center rounded-full"} style={{ width: 18, height: 18, flexShrink: 0 }}>
          <If when={status() === "succeeded"}>
            <Icon name="check" size={11} />
          </If>
          <If when={status() === "failed" || status() === "cancelled"}>
            <Icon name="x" size={11} />
          </If>
          <If when={status() === "running" || status() === "verifying"}>
            <View class="animate-spin">
              <Icon name="loader-circle" size={11} />
            </View>
          </If>
          <If when={status() === "waiting_approval"}>
            <Icon name="shield-check" size={11} />
          </If>
          <If when={status() === "waiting_question"}>
            <Icon name="message-square" size={11} />
          </If>
          <If when={status() === "blocked"}>
            <Icon name="circle-alert" size={11} />
          </If>
        </View>
        <Text class="font-mono text-[11.5px] text-muted-foreground">{t().localId}</Text>
        <Text class="text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>{t().objective}</Text>
        <If when={!!t().agent}>
          <Chip label={t().agent || ""} tone="accent" />
        </If>
        <If when={t().kind && t().kind !== "implement"}>
          <Chip label={t().kind} />
        </If>
        <Chip label={teamTaskLabel(status())} tone={teamTaskTone(status())} />
        <If when={t().durationMs > 0}>
          <Text class="text-[11px] text-muted-foreground">{formatDuration(t().durationMs)}</Text>
        </If>
        <If when={(t().usage ? t().usage.total : 0) > 0}>
          <Text class="text-[11px] text-muted-foreground">{formatTokens(t().usage.total)}</Text>
        </If>
        <View class="text-muted-foreground">
          <Icon name={props.collapsed() ? "chevron-right" : "chevron-down"} size={13} />
        </View>
      </View>

      <If when={!props.collapsed()}>
        <View class="flex-col gap-2 border-t border-border px-3.5 py-3">
          <If when={(t().dependsOn || []).length > 0}>
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <Text class="text-[11.5px] text-muted-foreground">依赖</Text>
              <Each of={t().dependsOn || []} key="index">
                {(dep) => <Chip label={dep()} tone={depTone(depStatus(dep()))} />}
              </Each>
            </View>
          </If>
          <If when={(t().writeScope || []).length > 0 || (t().resources || []).length > 0}>
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <If when={(t().writeScope || []).length > 0}>
                <Text class="text-[11.5px] text-muted-foreground">写入范围</Text>
                <Each of={t().writeScope || []} key="index">
                  {(scope) => <Text class="font-mono text-[11px] text-muted-foreground">{scope()}</Text>}
                </Each>
              </If>
              <If when={(t().resources || []).length > 0}>
                <Text class="text-[11.5px] text-muted-foreground">资源</Text>
                <Each of={t().resources || []} key="index">
                  {(res) => <Chip label={res()} />}
                </Each>
              </If>
            </View>
          </If>

          <Each of={pending()} key={(p) => p.id}>
            {(approval) => <TeamApprovalCard s={props.s} approval={() => approval()} />}
          </Each>

          <If when={!!t().pendingQuestion}>
            <QuestionCard
              question={() => t().pendingQuestion as PendingQuestion}
              onAnswer={(answer) => void props.s.answerQuestion((t().pendingQuestion as PendingQuestion).id, answer)}
            />
          </If>

          <If when={(t().tools || []).length > 0}>
            <View class="flex-col gap-[3px]">
              <Each of={t().tools || []} key={(tool, i) => tool.id || tool.name + ":" + i}>
                {(tool) => (
                  <View class="flex-row items-center gap-1.5">
                    <View class="text-muted-foreground">
                      <Icon name={toolIcon(tool().name)} size={12} />
                    </View>
                    <Text class="font-mono text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{tool().name}</Text>
                    <Text class="font-mono text-[11.5px] text-muted-foreground flex-1 truncate">{tool().arg}</Text>
                    <If when={tool().state === "running"}>
                      <View class="animate-spin text-muted-foreground">
                        <Icon name="loader-circle" size={11} />
                      </View>
                    </If>
                    <If when={tool().state === "done"}>
                      <View class="text-success">
                        <Icon name="check" size={11} />
                      </View>
                    </If>
                    <If when={tool().state === "failed"}>
                      <View class="text-danger">
                        <Icon name="circle-alert" size={11} />
                      </View>
                    </If>
                    <If when={tool().durationMs > 0}>
                      <Text class="text-[10.5px] text-muted-foreground">{formatDuration(tool().durationMs)}</Text>
                    </If>
                  </View>
                )}
              </Each>
            </View>
          </If>

          <If when={active()}>
            <If when={displayText() === ""}>
              <View class="flex-row items-center gap-1.5">
                <Text class="text-[13px] text-muted-foreground" style={{ lineHeight: 21.5 }}>
                  {status() === "waiting_approval" || status() === "waiting_question" ? "等待你的确认" : "Agent 正在处理任务"}
                </Text>
                <ActivityDots />
              </View>
            </If>
            <If when={displayText() !== ""}>
              <MarkdownText text={displayText} streaming={() => active()} />
            </If>
          </If>
          <If when={!active()}>
            <If when={displayText() !== ""}>
              <MarkdownText text={displayText} />
            </If>
            <If when={status() === "succeeded" && displayText() === ""}>
              <Text class="text-[12px] text-muted-foreground">任务已完成（无摘要）</Text>
            </If>
          </If>

          <If when={t().error !== null}>
            <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
              <Text class="text-[12px] text-danger">{t().error || ""}</Text>
            </View>
          </If>
        </View>
      </If>
    </View>
  );
}
