import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { ChatBlock } from "../../types";
import { MarkdownText } from "../../ui/markdown";
import { ActivityDots } from "../../ui/activity";
import { CompactionBlock } from "../chat/CompactionBlock";
import { ToolLine } from "./ToolLine";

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
}) {
  return (
    <View class="flex-col gap-2" style={{ minWidth: 0 }}>
      <Each of={props.blocks()} key={(b, i) => props.scope() + ":b" + i + ":" + b.kind}>
        {(block, index) => {
          const b = () => block();
          const key = () => props.scope() + ":b" + index() + ":" + b().kind;
          const isLast = () => index() === props.blocks().length - 1;
          const streaming = () => props.running() && isLast();
          const thinkOpen = () => {
            const explicit = props.expanded(key() + ":think");
            if (explicit !== undefined) return explicit;
            return b().kind === "thinking" && streaming();
          };
          return (
            <View class="flex-col" style={{ minWidth: 0 }}>
              <If when={b().kind === "text"}>
                <MarkdownText text={() => (b() as TextBlock).text} streaming={streaming} />
              </If>
              <If when={b().kind === "thinking"}>
                <View class="flex-col" style={{ flexShrink: 0 }}>
                  <View
                    class="flex-row items-center gap-2 px-2 py-1.5 rounded-[6px] hover:bg-surface-2 transition duration-150"
                    role="button"
                    accessibilityLabel={thinkOpen() ? "收起思考过程" : "展开思考过程"}
                    testID={"thinking-" + props.scope() + "-" + index()}
                    onPress={() => props.onExpandedChange(key() + ":think", !thinkOpen())}
                  >
                    <View class="text-faint">
                      <Icon name="sparkles" size={13} />
                    </View>
                    <Text class="text-[12px] text-muted-foreground" style={{ fontWeight: 550 }}>
                      {streaming() ? "正在思考" : "思考过程"}
                    </Text>
                    <If when={streaming()}>
                      <ActivityDots />
                    </If>
                    <View class="flex-1" />
                    <View class="text-faint">
                      <Icon name={thinkOpen() ? "chevron-up" : "chevron-down"} size={12} />
                    </View>
                  </View>
                  <If when={thinkOpen()}>
                    <View class="border-l-2 border-border pl-3 ml-3.5 my-1">
                      <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>
                        {(b() as ThinkBlock).text}
                      </Text>
                    </View>
                  </If>
                </View>
              </If>
              <If when={b().kind === "tools"}>
                <View class="flex-col rounded-[8px] border border-border bg-surface py-1 px-1">
                  <Each of={(b() as ToolsBlock).tools} key={(t, i) => props.scope() + ":t" + index() + ":" + t.key + ":" + i}>
                    {(tool, ti) => {
                      const tKey = () => key() + ":tool:" + ti();
                      return (
                        <ToolLine
                          tool={() => tool()}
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
                  aborted={() => (b() as CompactBlock).aborted}
                  errorMessage={() => (b() as CompactBlock).errorMessage}
                  pending={() => (b() as CompactBlock).pending}
                  open={() => !!props.expanded(key() + ":compact")}
                  onToggle={() => props.onExpandedChange(key() + ":compact", !props.expanded(key() + ":compact"))}
                />
              </If>
            </View>
          );
        }}
      </Each>
    </View>
  );
}
