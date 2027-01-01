import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { diffLineClass, parseDiffLines } from "../../lib/diff";
import { diffStats, kindMeta, shortSubject, toolAction, toolKind, toolNote } from "../../lib/tools";
import type { UiTool } from "../../types";
import { formatDuration } from "../../ui/format";
import { t } from "../../i18n";
import { Disclosure } from "../../ui/Disclosure";
import { COLOR_MOTION_CLASS } from "../../ui/motion";

/** One semantic step in the execution trace, expandable to error / diff / output. */
export function ToolRow(props: {
  tool: () => UiTool;
  expanded: () => boolean;
  onToggle: () => void;
}) {
  const tool = () => props.tool();
  const failed = () => tool().state === "failed";
  const running = () => tool().state === "running";
  const done = () => tool().state === "done";
  const hasDetail = () => !!(tool().error || tool().diff || tool().output);
  const open = () => hasDetail() && props.expanded();
  const stats = () => (tool().diff ? diffStats(tool().diff) : null);
  const note = () => toolNote(tool());
  const subject = () => shortSubject(tool().arg) || "—";
  const icon = () => kindMeta(toolKind(tool().name)).icon;

  return (
    <View class="flex-col border-b border-border">
      <View
        class={
          `flex-row items-start gap-2.5 px-3 py-[7px] ${COLOR_MOTION_CLASS} ` +
          (hasDetail() ? "hover:bg-surface-2" : "")
        }
        role={hasDetail() ? "button" : undefined}
        accessibilityLabel={toolAction(tool().name) + " " + subject()}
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
              {toolAction(tool().name)}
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
            <View class="animate-spin motion-reduce:animate-none text-muted-foreground">
              <Icon name="loader-circle" size={11} />
            </View>
            <Text class="text-[11px] text-muted-foreground">{t("status.runningTitle")}</Text>
          </If>
          <If when={done()}>
            <View class="text-success">
              <Icon name="check" size={11} />
            </View>
            <Text class="font-mono text-[11px] text-faint">
              {tool().durationMs > 0 ? formatDuration(tool().durationMs) : t("common.done")}
            </Text>
          </If>
          <If when={failed()}>
            <View class="text-danger">
              <Icon name="circle-alert" size={11} />
            </View>
            <Text class="text-[11px] text-danger">{t("status.failedTitle")}</Text>
            <If when={tool().durationMs > 0}>
              <Text class="font-mono text-[11px] text-faint">{formatDuration(tool().durationMs)}</Text>
            </If>
          </If>
          <If when={hasDetail()}>
            <View class="text-faint">
              <Icon name={open() ? "chevron-down" : "chevron-right"} size={12} />
            </View>
          </If>
        </View>
      </View>

      <Disclosure open={open()}>
        <View class="border-t border-border bg-surface-2 px-3 py-2.5">
          <View class="flex-col gap-2.5" style={{ paddingLeft: 30 }}>
            <If when={tool().error !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  {t("common.error")}
                </Text>
                <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-danger" style={{ lineHeight: 17 }}>
                    {tool().error}
                  </Text>
                </View>
              </View>
            </If>
            <If when={tool().diff !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  {t("common.change")}
                </Text>
                <View class="rounded-[8px] border border-border bg-surface px-2.5 py-2">
                  <Each of={parseDiffLines(tool().diff)} key="index">
                    {(line) => (
                      <Text class={"font-mono text-[11px] " + diffLineClass(line().kind)} style={{ lineHeight: 17 }}>
                        {line().text}
                      </Text>
                    )}
                  </Each>
                </View>
              </View>
            </If>
            <If when={tool().output !== ""}>
              <View class="flex-col gap-1">
                <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                  {t("common.output")}
                </Text>
                <View class="rounded-[8px] border border-border bg-surface px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
                    {tool().output}
                  </Text>
                </View>
              </View>
            </If>
          </View>
        </View>
      </Disclosure>
    </View>
  );
}
