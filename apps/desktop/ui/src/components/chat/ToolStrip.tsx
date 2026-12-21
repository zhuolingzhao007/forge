import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { UiTool } from "../../types";
import { formatDuration, toolIcon } from "../../ui/format";
import { Chip } from "../../ui/primitives";
import { ToolRow } from "./ToolRow";

function toolKey(turnId: string, tool: UiTool, index: number): string {
  return turnId + ":" + tool.key + ":" + index;
}

function chipWrapClass(tool: UiTool, retrying: boolean): string {
  if (retrying || tool.state === "running") return "border-primary bg-accent-weak text-accent";
  if (tool.state === "failed") return "border-danger bg-danger-weak text-danger";
  return "border-border bg-surface-2 text-muted-foreground";
}

/** Default-collapsed tool activity strip: live summary + chips when closed, full trace when opened. */
export function ToolStrip(props: {
  turnId: () => string;
  tools: () => UiTool[];
  running: () => boolean;
  canRetry: () => boolean;
  expanded: (key: string) => boolean;
  onToggle: (key: string) => void;
  onRetry: (callId: string) => Promise<boolean>;
}) {
  const open = signal(false);
  const retrying = signal<string | null>(null);
  const doneCount = () => props.tools().filter((tool) => tool.state === "done").length;
  const failedCount = () => props.tools().filter((tool) => tool.state === "failed").length;
  const runningTool = () => props.tools().find((tool) => tool.state === "running");
  const totalMs = () => props.tools().reduce((sum, tool) => sum + (tool.durationMs || 0), 0);

  const triggerRetry = async (tool: UiTool) => {
    if (!props.canRetry() || retrying() !== null || tool.state !== "failed") return;
    retrying.set(tool.key);
    try {
      await props.onRetry(tool.key);
    } finally {
      retrying.set(null);
    }
  };

  const openTool = (key: string) => {
    if (!open()) open.set(true);
    if (!props.expanded(key)) props.onToggle(key);
  };

  return (
    <If when={props.tools().length > 0}>
      <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
        <View
          class="flex-row items-center gap-2 px-3 py-[8px] transition duration-150 hover:bg-surface-2"
          role="button"
          accessibilityLabel={open() ? "收起工具详情" : "查看工具详情"}
          testID={"tool-strip-" + props.turnId()}
          onPress={() => open.update((value) => !value)}
        >
          <View class="items-center justify-center" style={{ width: 16, height: 16, flexShrink: 0 }}>
            <If when={props.running()}>
              <View class="animate-spin text-primary">
                <Icon name="loader-circle" size={14} />
              </View>
            </If>
            <If when={!props.running() && failedCount() > 0}>
              <View class="text-danger">
                <Icon name="circle-alert" size={14} />
              </View>
            </If>
            <If when={!props.running() && failedCount() === 0}>
              <View class="text-success">
                <Icon name="circle-check" size={14} />
              </View>
            </If>
          </View>

          <View class="flex-1 flex-row items-center gap-1.5" style={{ minWidth: 0 }}>
            <If when={props.running()}>
              <If when={runningTool() !== undefined}>
                <Text class="text-[12px] text-muted-foreground" style={{ flexShrink: 0 }}>正在执行</Text>
                <Text class="font-mono text-[12px] text-foreground truncate" style={{ fontWeight: 550 }}>
                  {runningTool()!.name}
                </Text>
                <Text class="font-mono text-[11.5px] text-muted-foreground truncate">{runningTool()!.arg}</Text>
              </If>
              <If when={runningTool() === undefined}>
                <Text class="text-[12px] text-muted-foreground">正在继续处理…</Text>
              </If>
            </If>
            <If when={!props.running()}>
              <Text class="text-[12px] text-foreground" style={{ fontWeight: 550, flexShrink: 0 }}>
                已执行 {props.tools().length} 个工具
              </Text>
              <If when={failedCount() > 0}>
                <Chip label={`${failedCount()} 失败`} tone="danger" />
              </If>
              <If when={totalMs() > 0}>
                <Text class="font-mono text-[11px] text-faint">{formatDuration(totalMs())}</Text>
              </If>
            </If>
          </View>

          <View class="flex-row items-center gap-1.5" style={{ flexShrink: 0 }}>
            <If when={props.running()}>
              <Text class="font-mono text-[11px] text-faint">{doneCount()}/{props.tools().length}</Text>
            </If>
            <Text class="text-[11.5px] text-muted-foreground">{open() ? "收起" : "查看详情"}</Text>
            <View class="text-muted-foreground">
              <Icon name={open() ? "chevron-up" : "chevron-down"} size={14} />
            </View>
          </View>
        </View>

        <View class="flex-row flex-wrap items-center gap-[5px] px-3 pb-[9px]">
          <Each of={props.tools()} key={(tool, index) => props.turnId() + ":" + tool.key + ":" + index}>
            {(tool, index) => {
              const key = () => toolKey(props.turnId(), tool(), index());
              const isRetrying = () => retrying() === tool().key;
              const retryable = () => tool().state === "failed" && props.canRetry();
              return (
                <View class={"flex-row items-center rounded-[6px] border overflow-hidden " + chipWrapClass(tool(), isRetrying())}>
                  <View
                    class="flex-row items-center gap-[4px] h-[22px] pl-[7px] pr-[6px] font-mono text-[10.5px] transition duration-150 hover:bg-surface"
                    role="button"
                    accessibilityLabel={`${tool().name} ${tool().state}`}
                    onPress={() => openTool(key())}
                  >
                    <If when={isRetrying() || tool().state === "running"}>
                      <View class="animate-spin">
                        <Icon name="loader-circle" size={11} />
                      </View>
                    </If>
                    <If when={!isRetrying() && tool().state === "failed"}>
                      <View class="text-danger">
                        <Icon name="circle-alert" size={11} />
                      </View>
                    </If>
                    <If when={!isRetrying() && tool().state !== "running" && tool().state !== "failed"}>
                      <View class="text-success">
                        <Icon name={toolIcon(tool().name)} size={11} />
                      </View>
                    </If>
                    <Text class="font-mono text-[10.5px]">{tool().name}</Text>
                    <If when={tool().state === "failed" && !isRetrying()}>
                      <Text class="font-mono text-[10.5px]">· 失败</Text>
                    </If>
                    <If when={isRetrying()}>
                      <Text class="text-[10px]">重试中</Text>
                    </If>
                  </View>
                  <If when={(retryable() || isRetrying()) && props.canRetry()}>
                    <If when={retryable() && !isRetrying()}>
                      <View
                        class="h-[22px] w-[24px] items-center justify-center text-danger transition duration-150 hover:bg-surface"
                        role="button"
                        accessibilityLabel={`重试 ${tool().name}`}
                        testID={"tool-chip-retry-" + tool().key}
                        onPress={() => void triggerRetry(tool())}
                      >
                        <Icon name="refresh-cw" size={11} />
                      </View>
                    </If>
                    <If when={isRetrying()}>
                      <View class="h-[22px] w-[24px] items-center justify-center">
                        <View class="animate-spin">
                          <Icon name="loader-circle" size={11} />
                        </View>
                      </View>
                    </If>
                  </If>
                </View>
              );
            }}
          </Each>
        </View>

        <If when={open()}>
          <View class="flex-col border-t border-border">
            <View class="flex-row items-center justify-between border-b border-border bg-surface-2 px-3 py-[5px]">
              <Text class="text-[10.5px] text-faint">点击任意工具行展开输出 / 变更 / 错误</Text>
              <Text class="text-[10.5px] text-faint">默认收起</Text>
            </View>
            <Each of={props.tools()} key={(tool, index) => props.turnId() + ":" + tool.key + ":" + index}>
              {(tool, index) => {
                const key = () => toolKey(props.turnId(), tool(), index());
                const isRetrying = () => retrying() === tool().key;
                return (
                  <ToolRow
                    tool={() => tool()}
                    first={() => index() === 0}
                    expanded={() => props.expanded(key())}
                    onToggle={() => props.onToggle(key())}
                    canRetry={() => props.canRetry()}
                    retrying={isRetrying}
                    onRetry={() => void triggerRetry(tool())}
                  />
                );
              }}
            </Each>
          </View>
        </If>
      </View>
    </If>
  );
}
