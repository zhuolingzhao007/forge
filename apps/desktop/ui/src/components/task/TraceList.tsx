import { Scroll, Text, View } from "nsh";
import type { MissionTraceItem } from "../../types";
import { timeHM } from "../../ui/format";

/** Shared trace list used for mission live output (and reusable by chat tool traces). */
export function TraceList(props: { items: () => MissionTraceItem[]; limit?: number; maxHeight?: number; showAttempt?: boolean }) {
  const list = () => {
    const all = props.items() || [];
    return all.slice(-(props.limit ?? 300));
  };
  return (
    <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
      <Scroll class="flex-col" style={{ maxHeight: props.maxHeight ?? 420 }}>
        <Each of={list()} key={(t) => String(t.id)}>
          {(t) => (
            <View class="flex-row items-start gap-2 px-3 py-1.5 border-b border-border">
              <Text class="font-mono text-[10px] text-faint" style={{ width: 56 }}>{timeHM(t().ts)}</Text>
              <If when={props.showAttempt !== false}>
                <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ width: 84 }}>{t().attemptId}</Text>
              </If>
              <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ width: 80 }}>{t().kind === "tool" ? (t().tool || "工具") : t().kind === "text" ? "输出" : "状态"}</Text>
              <Text class="text-[11px] text-foreground flex-1" style={{ lineHeight: 16 }}>{t().text}</Text>
            </View>
          )}
        </Each>
      </Scroll>
    </View>
  );
}
