import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { VerificationItem } from "../types";
import { formatDuration, outcomeLabel } from "./format";
import { Chip } from "./primitives";

export function DiffCard(props: { diffs: () => string[]; fileCount: () => number }) {
  const lines = () => {
    const out: { text: string; kind: string }[] = [];
    for (const diff of props.diffs()) {
      for (const raw of diff.split("\n")) {
        if (raw.startsWith("---") || raw.startsWith("+++") || raw.startsWith("diff --git") || raw.startsWith("index ")) continue;
        if (raw.startsWith("@@")) {
          out.push({ text: raw, kind: "hunk" });
        } else if (raw.startsWith("+")) {
          out.push({ text: raw, kind: "add" });
        } else if (raw.startsWith("-")) {
          out.push({ text: raw, kind: "del" });
        } else {
          out.push({ text: raw, kind: "ctx" });
        }
      }
    }
    return out;
  };
  const shown = () => lines().slice(0, 14);
  const rest = () => Math.max(0, lines().length - 14);
  const lineCls = (kind: string) => {
    if (kind === "add") return "text-success";
    if (kind === "del") return "text-danger";
    if (kind === "hunk") return "text-accent";
    return "text-muted-foreground";
  };
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>修改摘要</Text>
        <Chip label={`${props.fileCount()} 个文件`} />
      </View>
      <View class="flex-col bg-surface-2 px-3 py-2">
        <Each of={shown()} key="index">
          {(line) => (
            <Text class={"font-mono text-[11.5px] " + lineCls(line().kind)} style={{ lineHeight: 17.5 }}>
              {line().text}
            </Text>
          )}
        </Each>
        <If when={rest() > 0}>
          <Text class="font-mono text-[11px] text-faint pt-1">… 其余 {String(rest())} 行</Text>
        </If>
      </View>
    </View>
  );
}

export function VerificationCard(props: { item: () => VerificationItem }) {
  const tone = () => {
    if (props.item().outcome === "passed") return "success";
    if (props.item().outcome === "failed") return "danger";
    return "warning";
  };
  const icon = () => {
    if (props.item().outcome === "passed") return "circle-check";
    if (props.item().outcome === "failed") return "circle-alert";
    return "clock";
  };
  const colorCls = () => {
    if (tone() === "success") return "text-success";
    if (tone() === "danger") return "text-danger";
    return "text-warning";
  };
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class={colorCls()}>
          <Icon name={icon()} size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
          {props.item().level || "L2"} 验证{outcomeLabel(props.item().outcome)}
        </Text>
        <View class="flex-1" />
        <Text class="text-[11px] text-muted-foreground">
          {formatDuration(props.item().result.duration_ms || 0)}
        </Text>
      </View>
      <View class="flex-col gap-[2px] px-3 py-2.5">
        <Each of={props.item().result.checks || []} key={(c) => c.check_id}>
          {(check) => (
            <View class="flex-row items-center justify-between py-[3px] gap-2">
              <Text class="text-[12px] text-muted-foreground flex-1 truncate">
                {check().kind} · {check().check_id}
              </Text>
              <Text
                class={"text-[12px] " + (check().outcome === "passed" ? "text-success" : check().outcome === "failed" ? "text-danger" : "text-warning")}
                style={{ fontWeight: 550 }}
              >
                {outcomeLabel(check().outcome)} · {formatDuration(check().duration_ms)}
              </Text>
            </View>
          )}
        </Each>
        <If when={(props.item().result.checks || []).length === 0}>
          <Text class="text-[12px] text-muted-foreground">没有可执行的验证命令</Text>
        </If>
        <If when={(props.item().result.missing_checks || []).length > 0}>
          <View class="flex-row justify-between py-[3px] gap-2">
            <Text class="text-[12px] text-muted-foreground">未执行</Text>
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
              {(props.item().result.missing_checks || []).join(", ")}
            </Text>
          </View>
        </If>
      </View>
    </View>
  );
}
