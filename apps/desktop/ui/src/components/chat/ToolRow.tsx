import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { diffLineClass, parseDiffLines } from "../../lib/diff";
import { diffStats, kindMeta, shortSubject, toolAction, toolKind, toolNote } from "../../lib/tools";
import type { UiTool } from "../../types";
import { formatDuration } from "../../ui/format";

/** One semantic step in the execution trace, expandable to error / diff / output. */
export function ToolRow(props: {
  tool: () => UiTool;
  expanded: () => boolean;
  onToggle: () => void;
}) {
  const t = () => props.tool();
  const failed = () => t().state === "failed";
  const running = () => t().state === "running";
  const done = () => t().state === "done";
  const hasDetail = () => !!(t().error || t().diff || t().output);
  const open = () => hasDetail() && props.expanded();
  const stats = () => (t().diff ? diffStats(t().diff) : null);
  const note = () => toolNote(t());
  const subject = () => shortSubject(t().arg) || "—";
  const icon = () => kindMeta(toolKind(t().name)).icon;

  return (
    <View class="flex-col border-b border-border">
      <View
        class={
          "flex-row items-start gap-2.5 px-3 py-[7px] transition duration-150 " +
          (hasDetail() ? "hover:bg-surface-2" : "")
        }
        role={hasDetail() ? "button" : undefined}
        accessibilityLabel={toolAction(t().name) + " " + subject()}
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
          style={{ width: 20, height: 20, flexShrink: 0 }}
        >
          <Icon name={icon()} size={12} />
        </View>

        <View class="flex-1 flex-col gap-[1px]" style={{ minWidth: 0 }}>
          <View class="flex-row items-center gap-1.5" style={{ minWidth: 0 }}>
            <Text class="text-[11.5px] text-muted-foreground" style={{ flexShrink: 0 }}>
              {toolAction(t().name)}
            </Text>
            <Text class="font-mono text-[11.5px] text-foreground truncate" style={{ minWidth: 0 }}>
              {subject()}
            </Text>
          </View>
          <If when={failed() && note() !== ""}>
            <Text class="text-[11px] text-danger truncate">{note()}</Text>
          </If>
          <If when={!failed() && stats() !== null}>
            <View class="flex-row items-center gap-1.5">
              <Text class="font-mono text-[11px] text-success">+{stats()!.add}</Text>
              <Text class="font-mono text-[11px] text-danger">−{stats()!.del}</Text>
            </View>
          </If>
          <If when={!failed() && stats() === null && note() !== ""}>
            <Text class="text-[11px] text-muted-foreground truncate" style={{ minWidth: 0 }}>
              {note()}
            </Text>
          </If>
        </View>

        <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
          <If when={running()}>
            <View class="animate-spin text-muted-foreground">
              <Icon name="loader-circle" size={11} />
            </View>
            <Text class="text-[11px] text-muted-foreground">执行中</Text>
          </If>
          <If when={done()}>
            <View class="text-success">
              <Icon name="check" size={11} />
            </View>
            <Text class="font-mono text-[11px] text-faint">
              {t().durationMs > 0 ? formatDuration(t().durationMs) : "完成"}
            </Text>
          </If>
          <If when={failed()}>
            <View class="text-danger">
              <Icon name="circle-alert" size={11} />
            </View>
            <Text class="text-[11px] text-danger">失败</Text>
            <If when={t().durationMs > 0}>
              <Text class="font-mono text-[11px] text-faint">{formatDuration(t().durationMs)}</Text>
            </If>
          </If>
          <If when={hasDetail()}>
            <View class="text-faint">
              <Icon name={open() ? "chevron-down" : "chevron-right"} size={12} />
            </View>
          </If>
        </View>
      </View>

      <If when={open()}>
        <View class="border-t border-border bg-surface-2 px-3 py-2.5">
          <View class="flex-col gap-2.5" style={{ paddingLeft: 30 }}>
            <If when={t().error !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  错误
                </Text>
                <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-danger" style={{ lineHeight: 17 }}>
                    {t().error}
                  </Text>
                </View>
              </View>
            </If>
            <If when={t().diff !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  变更
                </Text>
                <View class="rounded-[8px] border border-border bg-surface px-2.5 py-2">
                  <Each of={parseDiffLines(t().diff)} key="index">
                    {(line) => (
                      <Text class={"font-mono text-[11px] " + diffLineClass(line().kind)} style={{ lineHeight: 17 }}>
                        {line().text}
                      </Text>
                    )}
                  </Each>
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
                    {t().output}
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
