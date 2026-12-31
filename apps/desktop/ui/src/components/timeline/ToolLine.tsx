import { reduceMotion, View, Text } from "nsh";
import { Icon } from "ui-native";
import { diffStats, kindMeta, shortSubject, toolAction, toolKind, toolNote } from "../../lib/tools";
import type { UiTool } from "../../types";
import { formatDuration } from "../../ui/format";
import { diffLineClass, parseDiffLines } from "../../lib/diff";
import { MOTION } from "../../ui/motion";
import { AnimatedIcon, EntryView } from "../../ui/MotionView";
import { Disclosure } from "../../ui/Disclosure";
import { t } from "../../i18n";

/** Compact one-line tool step shared by chat turns and mission worker traces. */
export function ToolLine(props: {
  tool: () => UiTool;
  expanded: () => boolean;
  onToggle: () => void;
  testID?: string;
  animateEntry?: boolean;
  active?: () => boolean;
}) {
  const tool = () => props.tool();
  const failed = () => tool().state === "failed" || !!tool().error;
  const running = () => tool().state === "running" && props.active?.() !== false;
  const hasDetail = () => !!(tool().error || tool().diff || tool().output);
  const open = () => hasDetail() && props.expanded();
  const stats = () => (tool().diff ? diffStats(tool().diff) : null);
  const note = () => toolNote(tool());
  const subject = () => shortSubject(tool().arg, 64) || tool().name;

  return (
    <EntryView enabled={!!props.animateEntry}>
      <Disclosure
        class="flex-col"
        style={{ flexShrink: 0 }}
        open={open()}
        animate={!running()}
        content={
          <View class="rounded-[8px] border border-border bg-surface-2 px-3 py-2 ml-[28px] my-1 flex-col gap-2">
            <If when={tool().error !== ""}>
              <View class="rounded-[6px] bg-danger-weak px-2 py-1.5">
                <Text class="font-mono text-[11px] text-danger" style={{ lineHeight: 17 }}>{tool().error}</Text>
              </View>
            </If>
            <If when={tool().diff !== ""}>
              <View class="rounded-[6px] border border-border bg-surface px-2.5 py-2">
                <Each of={parseDiffLines(tool().diff)} key="index">
                  {(line) => (
                    <Text class={"font-mono text-[11px] " + diffLineClass(line().kind)} style={{ lineHeight: 17 }}>
                      {line().text}
                    </Text>
                  )}
                </Each>
              </View>
            </If>
            <If when={tool().output !== ""}>
              <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
                {tool().output}
              </Text>
            </If>
          </View>
        }
      >
        <View
          class={"flex-row items-center gap-2 px-2 py-[6px] rounded-[6px] transition-colors duration-150 motion-reduce:transition-none " + (hasDetail() ? "hover:bg-surface-2" : "")}
          role={hasDetail() ? "button" : undefined}
          accessibilityState={hasDetail() ? { expanded: open() } : undefined}
          accessibilityLabel={toolAction(tool().name) + " " + subject()}
          testID={props.testID}
          onPress={() => {
            if (hasDetail()) props.onToggle();
          }}
        >
          <View
            class={
              "items-center justify-center rounded-[5px] border " +
              (failed() ? "border-danger bg-danger-weak text-danger" : "border-border bg-surface text-muted-foreground")
            }
            style={{ width: 20, height: 20, flexShrink: 0, transitionProperty: "background-color, border-color, color", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}
          >
            <AnimatedIcon name={failed() ? "circle-alert" : tool().state === "done" ? "check" : kindMeta(toolKind(tool().name)).icon} size={11} identity={tool().state + ":" + running() + ":" + failed()} />
          </View>
          <Text class="text-[12px] text-muted-foreground" style={{ flexShrink: 0 }}>
            {toolAction(tool().name)}
          </Text>
          <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate" style={{ minWidth: 0 }}>
            {subject()}
          </Text>

          <If when={stats() !== null && !failed()}>
            <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
              <Text class="font-mono text-[11px] text-success">+{stats()!.add}</Text>
              <Text class="font-mono text-[11px] text-danger">−{stats()!.del}</Text>
            </View>
          </If>
          <If when={stats() === null && failed()}>
            <Text class="text-[11px] text-danger truncate" style={{ maxWidth: 180, flexShrink: 0 }}>
              {note() || t("status.failedTitle")}
            </Text>
          </If>
          <If when={stats() === null && !failed() && running()}>
            <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
              <View class="animate-spin text-primary motion-reduce:animate-none" testID={"tool-running-" + tool().key}>
                <Icon name="loader-circle" size={11} />
              </View>
            </View>
          </If>
          <If when={stats() === null && !failed() && !running() && note() !== ""}>
            <Text class="text-[11px] text-faint truncate" style={{ maxWidth: 180, flexShrink: 0 }}>
              {note()}
            </Text>
          </If>
          <If when={tool().durationMs > 0 && !running()}>
            <Text class="font-mono text-[10.5px] text-faint" style={{ width: 40, textAlign: "right", flexShrink: 0 }}>
              {formatDuration(tool().durationMs)}
            </Text>
          </If>
          <If when={hasDetail()}>
            <View class="text-faint" style={{ flexShrink: 0, rotate: open() ? 90 : 0, transitionProperty: "transform", transitionDuration: reduceMotion() ? 0 : MOTION.base }}>
              <Icon name="chevron-right" size={11} />
            </View>
          </If>
        </View>
      </Disclosure>
    </EntryView>
  );
}
