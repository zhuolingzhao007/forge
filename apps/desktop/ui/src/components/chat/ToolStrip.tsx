import { Text, View } from "nsh";
import { Icon } from "ui-native";
import {
  groupDigest,
  groupSummary,
  groupTools,
  shortSubject,
  toolAction,
  type ToolKind,
} from "../../lib/tools";
import type { UiTool } from "../../types";
import { formatDuration } from "../../ui/format";
import { Chip } from "../../ui/primitives";
import { ToolRow } from "./ToolRow";
import { t } from "../../i18n";
import { Disclosure } from "../../ui/Disclosure";
import { COLOR_MOTION_CLASS } from "../../ui/motion";

function traceKey(scope: string): string {
  return scope + ":trace";
}

function groupKey(scope: string, kind: ToolKind): string {
  return scope + ":group:" + kind;
}

/**
 * Collapsible record of what the agent did. Collapsed it is a one-line digest;
 * expanded it groups calls by intent (edits, commands, searches, reads) so the
 * outcome reads like a report instead of a flat tool log.
 */
export function ToolStrip(props: {
  scope: () => string;
  tools: () => UiTool[];
  running: () => boolean;
  expanded: (key: string) => boolean | undefined;
  onExpandedChange: (key: string, value: boolean) => void;
}) {
  const open = () => !!props.expanded(traceKey(props.scope()));
  const toggle = () => props.onExpandedChange(traceKey(props.scope()), !open());
  const doneCount = () => props.tools().filter((tool) => tool.state === "done").length;
  const failedCount = () => props.tools().filter((tool) => tool.state === "failed").length;
  const totalMs = () => props.tools().reduce((sum, tool) => sum + (tool.durationMs || 0), 0);
  const runningTool = (): UiTool | undefined => {
    const tools = props.tools();
    for (let i = tools.length - 1; i >= 0; i -= 1) {
      if (tools[i].state === "running") return tools[i];
    }
    return undefined;
  };
  const title = () => {
    if (!props.running()) return t("mission.executionTrace");
    const tool = runningTool();
    if (!tool) return t("chat.modelThinking");
    const subject = shortSubject(tool.arg);
    return t("status.runningAction", { action: toolAction(tool.name), subject: subject ? " " + subject : "" });
  };

  return (
    <If when={props.tools().length > 0}>
      <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
        <View
          class={`flex-row items-center gap-2 px-3 py-[8px] ${COLOR_MOTION_CLASS} hover:bg-surface-2`}
          role="button"
          accessibilityLabel={open() ? t("action.collapseExecutionTrace") : t("action.expandTrace")}
          testID={"tool-strip-" + props.scope()}
          onPress={toggle}
        >
          <View class="items-center justify-center" style={{ width: 16, height: 16, flexShrink: 0 }}>
            <If when={props.running()}>
              <View class="animate-spin motion-reduce:animate-none text-primary">
                <Icon name="loader-circle" size={14} />
              </View>
            </If>
            <If when={!props.running() && failedCount() > 0}>
              <View class="text-danger">
                <Icon name="circle-alert" size={14} />
              </View>
            </If>
            <If when={!props.running() && failedCount() === 0}>
              <View class="text-success">
                <Icon name="circle-check" size={14} />
              </View>
            </If>
          </View>

          <View class="flex-1 flex-col gap-[1px] overflow-hidden" style={{ minWidth: 0 }}>
            <View class="flex-row items-center gap-1.5" style={{ minWidth: 0 }}>
              <Text
                class="text-[12px] text-foreground truncate"
                style={{ fontWeight: 550, minWidth: 0 }}
              >
                {title()}
              </Text>
              <If when={failedCount() > 0}>
                <Chip label={t("status.failedCount", { count: failedCount() })} tone="danger" />
              </If>
              <If when={!props.running() && totalMs() > 0}>
                <Text class="font-mono text-[11px] text-faint" style={{ flexShrink: 0 }}>
                  {formatDuration(totalMs())}
                </Text>
              </If>
            </View>
            <Text class="text-[11px] text-muted-foreground truncate" style={{ minWidth: 0 }}>
              {groupDigest(props.tools())}
            </Text>
          </View>

          <View class="flex-row items-center gap-1.5" style={{ flexShrink: 0 }}>
            <If when={props.running()}>
              <Text class="font-mono text-[11px] text-faint">
                {doneCount()}/{props.tools().length}
              </Text>
            </If>
            <Text class="text-[11.5px] text-muted-foreground">{open() ? t("action.collapse") : t("action.expand")}</Text>
            <View class="text-muted-foreground">
              <Icon name={open() ? "chevron-up" : "chevron-down"} size={14} />
            </View>
          </View>
        </View>

        <Disclosure open={open()}>
          <View class="flex-col border-t border-border">
            <Each of={groupTools(props.tools())} key={(group) => group.kind}>
              {(group) => {
                const g = () => group();
                const hasRunning = () => g().tools.some((tool) => tool.state === "running");
                const isOpen = () => {
                  const explicit = props.expanded(groupKey(props.scope(), g().kind));
                  if (explicit !== undefined) return explicit;
                  return g().kind === "edit" || g().kind === "command" || (props.running() && hasRunning());
                };
                return (
                  <View class="flex-col">
                    <View
                      class={`flex-row items-center gap-2 border-b border-border bg-surface-2 px-3 py-[6px] ${COLOR_MOTION_CLASS} hover:bg-surface`}
                      role="button"
                      accessibilityLabel={(isOpen() ? t("action.collapse") : t("action.expand")) + g().label}
                      onPress={() =>
                        props.onExpandedChange(groupKey(props.scope(), g().kind), !isOpen())
                      }
                    >
                      <View class="text-muted-foreground">
                        <Icon name={g().icon} size={13} />
                      </View>
                      <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 600 }}>
                        {g().label}
                      </Text>
                      <Text class="text-[11px] text-muted-foreground flex-1 truncate" style={{ minWidth: 0 }}>
                        {groupSummary(g())}
                      </Text>
                      <View class="text-faint" style={{ flexShrink: 0 }}>
                        <Icon name={isOpen() ? "chevron-up" : "chevron-down"} size={12} />
                      </View>
                    </View>

                    <Disclosure open={isOpen()}>
                      <Each
                        of={g().tools}
                        key={(tool, index) => props.scope() + ":" + tool.key + ":" + index}
                      >
                        {(tool, index) => {
                          const key = () => props.scope() + ":" + tool().key + ":" + index();
                          return (
                            <ToolRow
                              tool={() => tool()}
                              expanded={() => !!props.expanded(key())}
                              onToggle={() => props.onExpandedChange(key(), !props.expanded(key()))}
                            />
                          );
                        }}
                      </Each>
                    </Disclosure>
                  </View>
                );
              }}
            </Each>
          </View>
        </Disclosure>
      </View>
    </If>
  );
}
