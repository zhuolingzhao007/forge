import { View } from "nsh";
import type { ChatBlock } from "../../types";
import { MarkdownText } from "../../ui/markdown";
import { CompactionBlock } from "./CompactionBlock";
import { ThinkingBlock } from "./ThinkingBlock";
import { ToolStrip } from "./ToolStrip";

type TextBlock = Extract<ChatBlock, { kind: "text" }>;
type ThinkingBlockModel = Extract<ChatBlock, { kind: "thinking" }>;
type ToolsBlock = Extract<ChatBlock, { kind: "tools" }>;
type CompactionBlockModel = Extract<ChatBlock, { kind: "compaction" }>;

/** One chronological assistant block: reply text, reasoning, tools, or a compaction marker. */
export function TurnBlockView(props: {
  turnId: () => string;
  block: () => ChatBlock;
  index: () => number;
  last: () => boolean;
  running: () => boolean;
  expanded: (key: string) => boolean | undefined;
  onExpandedChange: (key: string, value: boolean) => void;
}) {
  const b = () => props.block();
  const scope = () => props.turnId() + ":block:" + props.index();
  const thinkKey = () => scope() + ":think";
  const compactKey = () => scope() + ":compact";
  const compactOpen = () => props.expanded(compactKey()) === true;
  const streaming = () => props.running() && props.last();
  const thinkOpen = () => {
    const explicit = props.expanded(thinkKey());
    if (explicit !== undefined) return explicit;
    // Auto-open only while the live model is still reasoning in this block.
    return streaming();
  };
  const toolsRunning = () => {
    if (!props.running()) return false;
    const block = b();
    if (block.kind !== "tools") return false;
    return block.tools.some((tool) => tool.state === "running") || props.last();
  };

  return (
    <View class="flex-col">
      <If when={b().kind === "text"}>
        <MarkdownText text={() => (b() as TextBlock).text} streaming={streaming} />
      </If>
      <If when={b().kind === "thinking"}>
        <ThinkingBlock
          scope={scope}
          text={() => (b() as ThinkingBlockModel).text}
          streaming={streaming}
          open={thinkOpen}
          onToggle={() => props.onExpandedChange(thinkKey(), !thinkOpen())}
        />
      </If>
      <If when={b().kind === "tools"}>
        <ToolStrip
          scope={scope}
          tools={() => (b() as ToolsBlock).tools}
          running={toolsRunning}
          expanded={props.expanded}
          onExpandedChange={props.onExpandedChange}
        />
      </If>
      <If when={b().kind === "compaction"}>
        <CompactionBlock
          scope={scope}
          reason={() => (b() as CompactionBlockModel).reason}
          tokensBefore={() => (b() as CompactionBlockModel).tokensBefore}
          summary={() => (b() as CompactionBlockModel).summary}
          aborted={() => (b() as CompactionBlockModel).aborted}
          errorMessage={() => (b() as CompactionBlockModel).errorMessage}
          pending={() => (b() as CompactionBlockModel).pending}
          open={compactOpen}
          onToggle={() => props.onExpandedChange(compactKey(), !compactOpen())}
        />
      </If>
    </View>
  );
}
