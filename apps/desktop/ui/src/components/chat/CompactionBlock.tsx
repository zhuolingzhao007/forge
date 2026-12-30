import { reduceMotion, Text, View } from "nsh";
import { Icon } from "ui-native";
import { ActivityDots } from "../../ui/activity";
import { formatTokens } from "../../ui/format";
import { Chip } from "../../ui/primitives";
import { Disclosure } from "../../ui/Disclosure";
import { COLOR_MOTION_CLASS, MOTION } from "../../ui/motion";

const REASON_LABEL: Record<string, string> = {
  threshold: "自动触发",
  overflow: "溢出恢复",
  manual: "手动压缩",
};

/** Divider card marking a context compaction (automatic threshold, overflow recovery, or manual). */
export function CompactionBlock(props: {
  scope: () => string;
  reason: () => string;
  tokensBefore: () => number;
  summary: () => string;
  aborted: () => boolean;
  errorMessage: () => string;
  pending: () => boolean;
  open: () => boolean;
  onToggle: () => void;
}) {
  const reasonLabel = () => REASON_LABEL[props.reason()] || props.reason() || "上下文压缩";
  const failed = () => props.errorMessage() !== "" || props.aborted();
  const title = () => {
    if (props.pending()) return "正在压缩上下文…";
    if (props.aborted()) return "上下文压缩已取消";
    if (props.errorMessage() !== "") return "上下文压缩失败";
    const before = props.tokensBefore();
    return before > 0 ? `上下文已压缩 · 压缩前 ${formatTokens(before)} tokens` : "上下文已压缩";
  };
  return (
    <Disclosure
      open={props.open()}
      animate={!props.pending()}
      class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden"
      content={
        <View class="border-t border-border px-3 py-2.5">
          <If when={props.errorMessage() !== ""}>
            <Text class="text-[12px] text-danger" style={{ lineHeight: 19 }}>{props.errorMessage()}</Text>
          </If>
          <If when={props.errorMessage() === "" && props.pending()}>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>正在总结早期对话，请稍候…</Text>
          </If>
          <If when={props.errorMessage() === "" && !props.pending()}>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>
              {props.aborted() ? "本次压缩已取消，未修改上下文。" : (props.summary() || "未生成摘要。")}
            </Text>
          </If>
        </View>
      }
    >
      <View
        class={"flex-row items-center gap-2 px-3 py-[8px] hover:bg-surface-2 " + COLOR_MOTION_CLASS}
        role="button"
        accessibilityLabel={props.open() ? "收起压缩摘要" : "展开压缩摘要"}
        testID={"compaction-" + props.scope()}
        onPress={() => props.onToggle()}
      >
        <View class={failed() ? "text-warning" : "text-muted-foreground"}>
          <Icon name="refresh-cw" size={14} />
        </View>
        <View class="flex-row items-center gap-1.5 flex-1" style={{ minWidth: 0 }}>
          <Text class="text-[12px] text-foreground truncate" style={{ fontWeight: 550 }}>{title()}</Text>
          <Chip label={reasonLabel()} />
          <If when={props.pending()}>
            <ActivityDots />
          </If>
        </View>
        <Text class="text-[11.5px] text-muted-foreground">{props.open() ? "收起" : "展开摘要"}</Text>
        <View class="text-muted-foreground" style={{ transform: [{ rotate: props.open() ? 180 : 0 }], transitionProperty: "transform", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}>
          <Icon name="chevron-down" size={14} />
        </View>
      </View>
    </Disclosure>
  );
}
