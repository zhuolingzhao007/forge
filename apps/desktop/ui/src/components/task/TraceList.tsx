import { Scroll, Text, View } from "nsh";
import type { MissionTraceItem } from "../../types";
import { timeHM } from "../../ui/format";
import { t } from "../../i18n";

/** Shared trace list used for mission live output (and reusable by chat tool traces). */
export function TraceList(props: { items: () => MissionTraceItem[]; limit?: number; maxHeight?: number; showAttempt?: boolean }) {
  const list = () => {
    const all = props.items() || [];
    return all.slice(-(props.limit ?? 300));
  };
  return (
    <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
      <Scroll class="flex-col" style={{ maxHeight: props.maxHeight ?? 420 }}>
        <Each of={list()} key={(item) => String(item.id)}>
          {(item) => (
            <View class="flex-row items-start gap-2 px-3 py-1.5 border-b border-border">
              <Text class="font-mono text-[10px] text-faint" style={{ width: 56 }}>{timeHM(item().ts)}</Text>
              <If when={props.showAttempt !== false}>
                <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ width: 84 }}>{item().attemptId}</Text>
              </If>
              <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ width: 80 }}>{item().kind === "tool" ? (item().tool || t("common.tools")) : item().kind === "text" ? t("common.output") : t("common.status")}</Text>
              <Text class="text-[11px] text-foreground flex-1" style={{ lineHeight: 16 }}>{item().text}</Text>
            </View>
          )}
        </Each>
      </Scroll>
    </View>
  );
}
