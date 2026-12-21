import { computed, Scroll, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { formatDuration, formatTokens, statusLabel, statusTone } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { buildInspectorModel, type InspectorStep } from "./presenter";

function Section(props: { title: string; children?: JSX.Element }) {
  return (
    <View class="flex-col border-t border-border px-3.5 py-2.5">
      <Text class="text-faint uppercase tracking-[0.05em] mb-2" style={{ fontSize: 11, fontWeight: 650 }}>
        {props.title}
      </Text>
      {props.children}
    </View>
  );
}

function Metric(props: { value: () => string; label: string }) {
  return (
    <View class="flex-col gap-[1px] rounded-[8px] border border-border bg-surface-2 px-[9px] py-[7px]">
      <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{props.value()}</Text>
      <Text class="text-[11px] text-muted-foreground">{props.label}</Text>
    </View>
  );
}

function StepRow(props: { step: () => InspectorStep }) {
  return (
    <View class="flex-row items-center gap-2">
      <View
        class={
          "items-center justify-center rounded-full " +
          (props.step().state === "done"
            ? "bg-success border border-success"
            : props.step().state === "fail"
              ? "bg-danger border border-danger"
              : props.step().state === "active"
                ? "bg-accent-weak border border-primary"
                : props.step().state === "skipped"
                  ? "border border-dashed border-border-strong"
                  : "border-[1.5px] border-border-strong")
        }
        style={{ width: 16, height: 16, flexShrink: 0 }}
      >
        <If when={props.step().state === "done"}>
          <View class="text-primary-foreground">
            <Icon name="check" size={10} />
          </View>
        </If>
        <If when={props.step().state === "fail"}>
          <View class="text-primary-foreground">
            <Icon name="x" size={10} />
          </View>
        </If>
        <If when={props.step().state === "active"}>
          <View class="rounded-full bg-primary" style={{ width: 6, height: 6 }} />
        </If>
        <If when={props.step().state === "skipped"}>
          <Text class="text-faint" style={{ fontSize: 10, lineHeight: 10 }}>–</Text>
        </If>
      </View>
      <Text
        class={
          "text-[12.5px] flex-1 truncate " +
          (props.step().state === "pending" || props.step().state === "skipped"
            ? "text-faint"
            : props.step().state === "fail"
              ? "text-danger"
              : "text-foreground")
        }
      >
        {props.step().label}
      </Text>
    </View>
  );
}

export function Inspector(props: { state: AppState }) {
  const s = props.state;
  const diagOpen = signal(false);

  const model = computed(() =>
    buildInspectorModel({
      teamRun: s.teamRun(),
      live: s.live(),
      busy: s.busy(),
      selectedRun: s.selectedRun(),
      runMeta: s.runMeta(),
      turnsCount: s.turns().length,
      report: s.report(),
      verification: s.verification(),
      files: s.files(),
      usage: s.usage(),
    })
  );

  return (
    <View
      class="flex-col border-l border-border bg-surface w-[320px] max-[1100px]:hidden"
      style={{ flexShrink: 0, minHeight: 0 }}
    >
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View class="flex-col">
          <View class="flex-row items-center justify-between px-3.5 pt-3 pb-2">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>运行检查器</Text>
            <Chip
              label={model().status === "idle" ? "空闲" : statusLabel(model().status)}
              tone={model().status === "idle" ? "default" : statusTone(model().status)}
            />
          </View>

          <Section title="执行步骤">
            <View class="flex-col gap-1.5">
              <Each of={model().steps} key={(step) => step.label}>
                {(step) => <StepRow step={() => step()} />}
              </Each>
            </View>
          </Section>

          <Section title="修改文件">
            <If when={model().files.length === 0}>
              <Text class="text-[12px] text-muted-foreground">暂无修改</Text>
            </If>
            <Each of={model().files} key={(f) => f.path}>
              {(f) => (
                <View
                  class={
                    "flex-row items-center gap-[7px] rounded-[6px] px-1.5 py-[5px] transition duration-150 " +
                    (s.selectedFile() === f().path ? "bg-accent-weak" : "hover:bg-surface-2")
                  }
                  role="button"
                  accessibilityLabel={`查看文件 ${f().path}`}
                  onPress={() => s.selectFile(f().path)}
                >
                  <View class="rounded-[4px] bg-success-weak px-[5px] py-[1px]">
                    <Text class="text-success" style={{ fontSize: 10, fontWeight: 550 }}>
                      {f().tool === "write_file" ? "A" : "M"}
                    </Text>
                  </View>
                  <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{f().path}</Text>
                  <If when={s.selectedFile() === f().path}>
                    <View class="rounded-[4px] bg-accent-weak px-[5px] py-[1px]">
                      <Text class="text-accent" style={{ fontSize: 10, fontWeight: 550 }}>已选</Text>
                    </View>
                  </If>
                </View>
              )}
            </Each>
          </Section>

          <Section title="度量和成本">
            <View class="grid grid-cols-2 gap-2">
              <Metric value={() => formatDuration(model().durationMs)} label="实际耗时" />
              <Metric value={() => String(model().toolCount)} label="工具调用" />
              <Metric value={() => formatTokens(model().tokenCount)} label="Tokens" />
              <Metric value={() => String(model().fileCount)} label="修改文件" />
            </View>
          </Section>

          <Section title="诊断">
            <Btn variant="pill" class="w-full" onPress={() => diagOpen.update((v) => !v)} testID="diag-toggle">
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>
                {diagOpen() ? "收起事件与 Span" : "展开事件与 Span"}
              </Text>
            </Btn>
            <If when={diagOpen()}>
              <View class="mt-2">
                <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17.6 }}>
                  {s.events().length === 0
                    ? "暂无事件"
                    : s.events().map((e) => `#${e.seq} ${e.type}`).join("\n")}
                </Text>
                <If when={s.report() !== null}>
                  <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17.6 }}>
                    {"\n"}
                    {`spans ${s.report()!.span_count} · tools ${s.report()!.tool_calls} · ${formatDuration(s.report()!.wall_time_ms)}`}
                  </Text>
                </If>
              </View>
            </If>
          </Section>
        </View>
      </Scroll>
    </View>
  );
}
