import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { diffLineClass, parseDiffLines } from "../../lib/diff";
import type { UiTool } from "../../types";
import { formatDuration, toolIcon, toolLabel } from "../../ui/format";
import { Btn } from "../../ui/primitives";

type ToolView = UiTool;

const OUTPUT_LIMIT = 16;
const DIFF_LIMIT = 14;

function outputPreview(text: string): string {
  const lines = text.split("\n");
  if (lines.length <= OUTPUT_LIMIT) return text;
  return lines.slice(0, OUTPUT_LIMIT).join("\n") + `\n… 其余 ${lines.length - OUTPUT_LIMIT} 行`;
}

/** Compact tool-call row inside a ToolStrip, expandable to error/diff/output with retry on failure. */
export function ToolRow(props: {
  tool: () => ToolView;
  first: () => boolean;
  expanded: () => boolean;
  onToggle: () => void;
  canRetry: () => boolean;
  retrying: () => boolean;
  onRetry: () => void;
}) {
  const t = () => props.tool();
  const failed = () => t().state === "failed";
  const running = () => t().state === "running";
  const done = () => t().state === "done";
  const hasDetail = () => !!(t().error || t().diff || t().output);
  const open = () => hasDetail() && props.expanded();
  const diffShown = () => parseDiffLines(t().diff).slice(0, DIFF_LIMIT);
  const diffRest = () => Math.max(0, parseDiffLines(t().diff).length - DIFF_LIMIT);

  return (
    <View class={"flex-col " + (props.first() ? "" : "border-t border-border")}>
      <View
        class={
          "flex-row items-start gap-2.5 px-3 py-[8px] transition duration-150 " +
          (hasDetail() ? "hover:bg-surface-2" : "")
        }
        role={hasDetail() ? "button" : undefined}
        accessibilityLabel={t().name + (t().arg ? " " + t().arg : "")}
        onPress={() => {
          if (hasDetail()) props.onToggle();
        }}
      >
        <View
          class={
            "items-center justify-center rounded-[6px] border mt-[1px] " +
            (failed()
              ? "border-danger bg-danger-weak text-danger"
              : "border-border bg-surface-2 text-muted-foreground")
          }
          style={{ width: 22, height: 22, flexShrink: 0 }}
        >
          <Icon name={toolIcon(t().name)} size={13} />
        </View>
        <View class="flex-1 flex-col gap-[1px]" style={{ minWidth: 0 }}>
          <View class="flex-row items-center gap-1.5">
            <Text class="font-mono text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t().name}</Text>
            <If when={toolLabel(t().name) !== ""}>
              <View class="rounded-[4px] border border-border bg-surface-2 px-[4px]" style={{ flexShrink: 0 }}>
                <Text class="text-[10.5px] text-faint" style={{ lineHeight: 15 }}>{toolLabel(t().name)}</Text>
              </View>
            </If>
            <View class="flex-1" />
            <If when={props.retrying()}>
              <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
                <View class="animate-spin text-primary">
                  <Icon name="loader-circle" size={11} />
                </View>
                <Text class="text-[11px] text-primary">重试中</Text>
              </View>
            </If>
            <If when={!props.retrying() && running()}>
              <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
                <View class="animate-spin text-muted-foreground">
                  <Icon name="loader-circle" size={11} />
                </View>
                <Text class="text-[11px] text-muted-foreground">执行中</Text>
              </View>
            </If>
            <If when={!props.retrying() && done()}>
              <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
                <View class="text-success">
                  <Icon name="check" size={11} />
                </View>
                <Text class="font-mono text-[11px] text-faint">
                  {t().durationMs > 0 ? formatDuration(t().durationMs) : "完成"}
                </Text>
              </View>
            </If>
            <If when={!props.retrying() && failed()}>
              <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
                <View class="text-danger">
                  <Icon name="circle-alert" size={11} />
                </View>
                <Text class="text-[11px] text-danger">失败</Text>
                <If when={t().durationMs > 0}>
                  <Text class="font-mono text-[11px] text-faint">{formatDuration(t().durationMs)}</Text>
                </If>
              </View>
            </If>
            <If when={hasDetail()}>
              <View class="text-faint" style={{ flexShrink: 0 }}>
                <Icon name={open() ? "chevron-down" : "chevron-right"} size={12} />
              </View>
            </If>
          </View>
          <Text class="font-mono text-[11.5px] text-muted-foreground truncate" style={{ lineHeight: 17 }}>
            {t().arg || "—"}
          </Text>
        </View>
      </View>

      <If when={open()}>
        <View class="border-t border-border bg-surface-2 px-3 py-2.5">
          <View class="flex-col gap-2.5" style={{ paddingLeft: 32 }}>
            <If when={t().error !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  错误
                </Text>
                <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-danger" style={{ lineHeight: 17 }}>{t().error}</Text>
                </View>
              </View>
            </If>
            <If when={failed() && props.canRetry()}>
              <View class="flex-row items-center gap-2">
                <Btn variant="pill" onPress={() => props.onRetry()} disabled={props.retrying()} testID={"tool-retry-" + t().key}>
                  <View class={props.retrying() ? "animate-spin" : ""}>
                    <Icon name="refresh-cw" size={12} />
                  </View>
                  <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {props.retrying() ? "重试中…" : "重试"}
                  </Text>
                </Btn>
                <Text class="text-[11px] text-faint">重新执行该工具调用</Text>
              </View>
            </If>
            <If when={t().diff !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  变更
                </Text>
                <View class="rounded-[8px] border border-border bg-surface px-2.5 py-2">
                  <Each of={diffShown()} key="index">
                    {(line) => (
                      <Text class={"font-mono text-[11px] " + diffLineClass(line().kind)} style={{ lineHeight: 17 }}>
                        {line().text}
                      </Text>
                    )}
                  </Each>
                  <If when={diffRest() > 0}>
                    <Text class="font-mono text-[10.5px] text-faint pt-1">… 其余 {String(diffRest())} 行</Text>
                  </If>
                </View>
              </View>
            </If>
            <If when={t().output !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  输出
                </Text>
                <View class="rounded-[8px] border border-border bg-surface px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
                    {outputPreview(t().output)}
                  </Text>
                </View>
              </View>
            </If>
          </View>
        </View>
      </If>
    </View>
  );
}
