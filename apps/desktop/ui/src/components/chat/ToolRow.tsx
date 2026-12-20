import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { UiTool } from "../../types";
import { formatDuration, toolIcon } from "../../ui/format";

type ToolView = UiTool;

function outputPreview(tool: ToolView): string {
  const text = tool.error ? tool.error : tool.output;
  if (!text) return "";
  const lines = text.split("\n");
  if (lines.length <= 16) return text;
  return lines.slice(0, 16).join("\n") + `\n… 其余 ${lines.length - 16} 行`;
}

/** Expandable tool-call row in the chat thread. */
export function ToolRow(props: { tool: () => ToolView; expanded: () => boolean; onToggle: () => void }) {
  return (
    <View class="flex-col my-2 rounded-[8px] border border-border bg-surface overflow-hidden">
      <View
        class="flex-row items-center gap-2 px-[10px] py-[7px] transition duration-150 hover:bg-surface-2"
        role="button"
        accessibilityLabel={props.tool().name}
        onPress={() => props.onToggle()}
      >
        <View class="text-muted-foreground">
          <Icon name={toolIcon(props.tool().name)} size={14} />
        </View>
        <Text class="text-[12px] text-foreground font-mono" style={{ fontWeight: 550 }}>
          {props.tool().name}
        </Text>
        <Text class="flex-1 text-[12px] text-muted-foreground font-mono truncate">
          {props.tool().arg}
        </Text>
        <View class="flex-row items-center gap-1">
          <If when={props.tool().state === "running"}>
            <View class="animate-spin text-muted-foreground">
              <Icon name="loader-circle" size={11} />
            </View>
            <Text class="text-[11px] text-muted-foreground">执行中</Text>
          </If>
          <If when={props.tool().state === "done"}>
            <View class="text-success">
              <Icon name="check" size={11} />
            </View>
            <Text class="text-[11px] text-success">
              {props.tool().durationMs > 0 ? formatDuration(props.tool().durationMs) : "完成"}
            </Text>
          </If>
          <If when={props.tool().state === "failed"}>
            <View class="text-danger">
              <Icon name="circle-alert" size={11} />
            </View>
            <Text class="text-[11px] text-danger">失败</Text>
          </If>
        </View>
      </View>
      <If when={props.expanded()}>
        <View class="border-t border-border bg-surface-2 px-3 py-2">
          <Text class="font-mono text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {outputPreview(props.tool()) || "（展开后没有更多输出）"}
          </Text>
        </View>
      </If>
    </View>
  );
}
