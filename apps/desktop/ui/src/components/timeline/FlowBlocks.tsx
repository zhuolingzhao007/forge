import { computed, reduceMotion, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { ChatBlock } from "../../types";
import { MarkdownText } from "../../ui/markdown";
import { ActivityDots } from "../../ui/activity";
import { CompactionBlock } from "../chat/CompactionBlock";
import { ToolLine } from "./ToolLine";
import { MOTION } from "../../ui/motion";
import { EntryView } from "../../ui/MotionView";
import { Disclosure } from "../../ui/Disclosure";
import { createEntryTracker } from "../../ui/motionEntry";
import { t } from "../../i18n";

type TextBlock = Extract<ChatBlock, { kind: "text" }>;
type ThinkBlock = Extract<ChatBlock, { kind: "thinking" }>;
type ToolsBlock = Extract<ChatBlock, { kind: "tools" }>;
type CompactBlock = Extract<ChatBlock, { kind: "compaction" }>;

/** Renders a continuous stream of thinking, tool calls and markdown without heavy nested cards. */
export function FlowBlocks(props: {
  scope: () => string;
  blocks: () => ChatBlock[];
  running: () => boolean;
  expanded: (key: string) => boolean | undefined;
  onExpandedChange: (key: string, value: boolean) => void;
  animateInitial?: boolean;
}) {
  const blockKey = (block: ChatBlock, index: number) => props.scope() + ":b" + index + ":" + block.kind;
  const keys = (blocks: ChatBlock[]) => blocks.flatMap((block, index) => {
    const key = blockKey(block, index);
    return [key, ...(block.kind === "tools" ? block.tools.map((tool, i) => key + ":tool:" + tool.key + ":" + i) : [])];
  });
  // shortcut: empty historical flows baseline their first content, distinguish fresh team starts when trace-load state is exposed.
  const track = createEntryTracker(props.scope(), props.animateInitial ? [] : keys(props.blocks()), !props.animateInitial);
  const entries = computed(() => {
    const blocks = props.blocks();
    return { blocks, added: track(props.scope(), keys(blocks)) };
  });
  return (
    <View class="flex-col gap-2" style={{ minWidth: 0 }}>
      <Each of={entries().blocks} key={blockKey}>
        {(block, index) => {
          const b = () => block();
          const key = () => blockKey(b(), index());
          const enter = b().kind !== "tools" && entries().added.has(key());
          const isLast = () => index() === props.blocks().length - 1;
          const streaming = () => props.running() && isLast();
          const thinkOpen = () => {
            const explicit = props.expanded(key() + ":think");
            if (explicit !== undefined) return explicit;
            return b().kind === "thinking" && streaming();
          };
          return (
            <EntryView enabled={enter} class="flex-col" style={{ minWidth: 0 }} testID={"flow-block-" + key()}>
              <If when={b().kind === "text"}>
                <MarkdownText text={() => (b() as TextBlock).text} streaming={streaming} />
              </If>
              <If when={b().kind === "thinking"}>
                <Disclosure
                  class="flex-col"
                  style={{ flexShrink: 0 }}
                  open={thinkOpen()}
                  animate={!streaming()}
                  content={
                    <View class="border-l-2 border-border pl-3 ml-3.5 my-1">
                      <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>
                        {(b() as ThinkBlock).text}
                      </Text>
                    </View>
                  }
                >
                  <View
                    class="flex-row items-center gap-2 px-2 py-1.5 rounded-[6px] hover:bg-surface-2 transition-colors duration-150 motion-reduce:transition-none"
                    role="button"
                    accessibilityState={{ expanded: thinkOpen() }}
                    accessibilityLabel={thinkOpen() ? t("action.collapseReasoning") : t("action.expandReasoning")}
                    testID={"thinking-" + props.scope() + "-" + index()}
                    onPress={() => props.onExpandedChange(key() + ":think", !thinkOpen())}
                  >
                    <View class="text-faint">
                      <Icon name="sparkles" size={13} />
                    </View>
                    <Text class="text-[12px] text-muted-foreground" style={{ fontWeight: 550 }}>
                      {streaming() ? t("status.thinkingTitle") : t("chat.reasoningProcess")}
                    </Text>
                    <If when={streaming()}>
                      <ActivityDots />
                    </If>
                    <View class="flex-1" />
                    <View class="text-faint motion-reduce:transition-none" style={{ rotate: thinkOpen() ? 180 : 0, transitionProperty: "transform", transitionDuration: reduceMotion() ? 0 : MOTION.base }}>
                      <Icon name="chevron-down" size={12} />
                    </View>
                  </View>
                </Disclosure>
              </If>
              <If when={b().kind === "tools"}>
                <View class="flex-col rounded-[8px] border border-border bg-surface py-1 px-1">
                  <Each of={(b() as ToolsBlock).tools} key={(t, i) => props.scope() + ":t" + index() + ":" + t.key + ":" + i}>
                    {(tool, ti) => {
                      const tKey = () => key() + ":tool:" + ti();
                      return (
                        <ToolLine
                          tool={() => tool()}
                          active={props.running}
                          animateEntry={entries().added.has(key() + ":tool:" + tool().key + ":" + ti())}
                          expanded={() => !!props.expanded(tKey())}
                          onToggle={() => props.onExpandedChange(tKey(), !props.expanded(tKey()))}
                        />
                      );
                    }}
                  </Each>
                </View>
              </If>
              <If when={b().kind === "compaction"}>
                <CompactionBlock
                  scope={key}
                  reason={() => (b() as CompactBlock).reason}
                  tokensBefore={() => (b() as CompactBlock).tokensBefore}
                  summary={() => (b() as CompactBlock).summary}
                  aborted={() => (b() as CompactBlock).aborted || (!props.running() && (b() as CompactBlock).pending)}
                  errorMessage={() => (b() as CompactBlock).errorMessage}
                  pending={() => props.running() && (b() as CompactBlock).pending}
                  open={() => !!props.expanded(key() + ":compact")}
                  onToggle={() => props.onExpandedChange(key() + ":compact", !props.expanded(key() + ":compact"))}
                />
              </If>
            </EntryView>
          );
        }}
      </Each>
    </View>
  );
}
