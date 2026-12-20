import { Scroll, signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { VerificationItem } from "../types";
import { formatDuration, outcomeLabel } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";

const LEVELS = [
  { value: "L1", desc: "类型检查与 lint" },
  { value: "L2", desc: "定向测试与单测" },
  { value: "L3", desc: "全量测试" },
  { value: "L4", desc: "集成测试" },
  { value: "L5", desc: "发布前完整验证" },
];

function ResultCard(props: { item: () => VerificationItem }) {
  const cls = () => {
    if (props.item().outcome === "passed") return "text-success";
    if (props.item().outcome === "failed") return "text-danger";
    return "text-warning";
  };
  const tone = () => {
    if (props.item().outcome === "passed") return "success" as const;
    if (props.item().outcome === "failed") return "danger" as const;
    return "warning" as const;
  };
  return (
    <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3.5 py-2.5">
        <View class={cls()}>
          <Icon name={props.item().outcome === "passed" ? "circle-check" : props.item().outcome === "failed" ? "circle-alert" : "clock"} size={15} />
        </View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
          {props.item().level} 验证{outcomeLabel(props.item().outcome)}
        </Text>
        <View class="flex-1" />
        <If when={props.item().result.cached === true}>
          <Chip label="缓存命中" />
        </If>
        <Text class="text-[11.5px] text-muted-foreground">
          {formatDuration(props.item().result.duration_ms || 0)}
        </Text>
      </View>
      <View class="flex-col gap-1 px-3.5 py-2.5">
        <Each of={props.item().result.checks || []} key={(c) => c.check_id}>
          {(check) => (
            <View class="flex-col gap-1 py-1">
              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {check().kind} · {check().check_id}
                </Text>
                <Text
                  class={"text-[12px] " + (check().outcome === "passed" ? "text-success" : check().outcome === "failed" ? "text-danger" : "text-warning")}
                  style={{ fontWeight: 550 }}
                >
                  {outcomeLabel(check().outcome)} · {formatDuration(check().duration_ms)}
                </Text>
              </View>
              <If when={check().outcome !== "passed" && ((check().stderr_tail || "") !== "" || (check().stdout_tail || "") !== "" || !!check().error)}>
                <View class="rounded-[6px] bg-surface-2 px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
                    {[check().error || "", check().stderr_tail || "", check().stdout_tail || ""].filter((x) => x !== "").join("\n")}
                  </Text>
                </View>
              </If>
            </View>
          )}
        </Each>
        <If when={(props.item().result.checks || []).length === 0}>
          <Text class="text-[12px] text-muted-foreground">没有发现可执行的验证命令</Text>
        </If>
        <If when={(props.item().result.missing_checks || []).length > 0}>
          <View class="flex-row items-center justify-between gap-2 pt-1">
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

export function VerifyView(props: { state: AppState }) {
  const s = props.state;
  const level = signal("L2");
  const levelDesc = () => {
    const found = LEVELS.find((l) => l.value === level());
    return found ? found.desc : "";
  };
  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 44, flexShrink: 0 }}>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>验证</Text>
        <If when={s.selectedRun() !== null}>
          <Text class="text-[11.5px] text-muted-foreground">Run {s.selectedRun()!.slice(0, 8)}</Text>
        </If>
      </View>
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View
          class="flex-col gap-3"
          style={{ width: "100%", maxWidth: 820, alignSelf: "center", paddingLeft: 16, paddingRight: 16, paddingTop: 20, paddingBottom: 24 }}
        >
          <If when={s.project() === null}>
            <View class="items-center pt-16">
              <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有打开项目</Text>
              <Text class="text-[13px] text-muted-foreground pt-1.5">在顶部选择项目后即可运行验证。</Text>
            </View>
          </If>
          <If when={s.project() !== null}>
            <View class="flex-col gap-3 rounded-[10px] border border-border bg-surface px-3.5 py-3">
              <View class="flex-row items-center justify-between gap-3">
                <View class="flex-col gap-0.5 flex-1" style={{ minWidth: 0 }}>
                  <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
                    项目 {s.project()!.name}
                  </Text>
                  <Text class="text-[11.5px] text-muted-foreground truncate">
                    {levelDesc()} · 自动优先使用 .agent/project.toml 声明的命令
                  </Text>
                </View>
                <Btn
                  variant="primary"
                  disabled={s.verifyBusy()}
                  onPress={() => void s.runVerify(level())}
                  testID="run-verify"
                >
                  <If when={s.verifyBusy()}>
                    <View class="animate-spin text-primary-foreground">
                      <Icon name="loader-circle" size={13} />
                    </View>
                  </If>
                  <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                    {s.verifyBusy() ? "验证中…" : "运行验证"}
                  </Text>
                </Btn>
              </View>
              <View class="flex-row items-center gap-1.5 flex-wrap">
                <Each of={LEVELS} key={(l) => l.value}>
                  {(l) => (
                    <Btn
                      variant="pill"
                      class={level() === l().value ? "bg-accent-weak border-accent-weak text-accent" : ""}
                      onPress={() => level.set(l().value)}
                      accessibilityLabel={`验证级别 ${l().value}`}
                    >
                      <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{l().value}</Text>
                    </Btn>
                  )}
                </Each>
              </View>
            </View>

            <If when={s.verification().length === 0}>
              <View class="flex-col items-center gap-2 pt-10 px-4">
                <View class="text-faint">
                  <Icon name="circle-check" size={28} />
                </View>
                <Text class="text-[13px] text-muted-foreground text-center" style={{ lineHeight: 21 }}>
                  还没有验证结果。选择级别后点击「运行验证」，结果会记录到当前运行。
                </Text>
              </View>
            </If>
            <Each of={s.verification()} key="index">
              {(item) => <ResultCard item={() => item()} />}
            </Each>
          </If>
        </View>
      </Scroll>
    </View>
  );
}
