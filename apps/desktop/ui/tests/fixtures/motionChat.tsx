import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import type { ChatBlock } from "../../src/types";
import { FlowBlocks } from "../../src/components/timeline/FlowBlocks";
import { Btn } from "../../src/ui/primitives";

function MotionChat() {
  const blocks = signal<ChatBlock[]>([]);
  const running = signal(true);
  const expanded = signal<Record<string, boolean>>({});
  return (
    <View class="flex-1 flex-col gap-4 p-6 bg-background" style={{ height: "100%" }}>
      <Btn testID="motion-first-snapshot" onPress={() => blocks.set([{ kind: "thinking", text: "思考第一段" }])}><Text>首个快照</Text></Btn>
      <Btn testID="motion-stream-text" onPress={() => blocks.set([{ kind: "thinking", text: "思考第一段，继续增量输出" }])}><Text>增量文字</Text></Btn>
      <Btn testID="motion-start-tools" onPress={() => blocks.set([
        { kind: "tools", tools: [{ key: "active-tool", name: "read_file", arg: "src/main.ts", path: "src/main.ts", state: "running", durationMs: 0, output: "", diff: "", error: "" }] },
        { kind: "compaction", reason: "manual", tokensBefore: 10, summary: "", aborted: false, errorMessage: "", pending: true },
      ])}><Text>运行工具和压缩</Text></Btn>
      <Btn testID="motion-finish" onPress={() => running.set(false)}><Text>完成</Text></Btn>
      <Each of={["history", "fresh"]} key={(scope) => scope}>
        {(scope) => (
          <FlowBlocks
            scope={scope}
            blocks={blocks}
            running={running}
            animateInitial={scope() === "fresh"}
            expanded={(key) => expanded()[key]}
            onExpandedChange={(key, value) => expanded.update((current) => ({ ...current, [key]: value }))}
          />
        )}
      </Each>
    </View>
  );
}

mount(() => <Window id="main"><MotionChat /></Window>);
