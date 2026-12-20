import { Scroll, signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { FileItem, VerificationItem } from "../types";
import { formatDuration, formatTokens, outcomeLabel, statusLabel, statusTone } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";

type Step = { label: string; state: "done" | "active" | "pending" | "fail" };

function Section(props: { title: string; children?: any }) {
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

function StepRow(props: { step: () => Step }) {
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
      </View>
      <Text
        class={
          "text-[12.5px] flex-1 truncate " +
          (props.step().state === "pending" ? "text-faint" : props.step().state === "fail" ? "text-danger" : "text-foreground")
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

  const filesList = (): FileItem[] => {
    const tr = s.teamRun();
    if (tr && !tr.running && s.files().length > 0) return s.files();
    if (tr) {
      const derived: FileItem[] = [];
      for (const task of tr.tasks) {
        for (const t of task.tools || []) {
          if ((t.name === "write_file" || t.name === "edit_file") && t.state === "done") {
            const path = t.arg.split(" · ")[0];
            if (path && !derived.some((f) => f.path === path)) {
              derived.push({ path, tool: t.name });
            }
          }
        }
      }
      if (derived.length > 0) return derived;
      if (!tr.running) return s.files();
    }
    const lv = s.live();
    if (lv) {
      const derived: FileItem[] = [];
      for (const t of lv.tools) {
        if ((t.name === "write_file" || t.name === "edit_file") && (t.state === "done" || t.state === "failed")) {
          const path = t.arg.split(" · ")[0];
          if (t.state === "done" && path && !derived.some((f) => f.path === path)) {
            derived.push({ path, tool: t.name });
          }
        }
      }
      if (derived.length > 0) return derived;
    }
    return s.files();
  };

  const latestVerification = (): VerificationItem | null => {
    const tr = s.teamRun();
    if (tr && tr.verification) return tr.verification;
    const list = s.verification();
    return list.length > 0 ? list[list.length - 1] : null;
  };

  const steps = (): Step[] => {
    const tr = s.teamRun();
    if (tr) {
      const total = tr.tasks.length;
      const done = tr.tasks.filter((t) => t.status === "succeeded").length;
      const anyRunningTask = tr.tasks.some((t) => t.status === "running" || t.status === "verifying" || t.status === "waiting_approval");
      const filesCount = filesList().length;
      const v = latestVerification();
      const taskStep: Step = {
        label: tr.running ? `团队执行中 (${done}/${total})` : `团队任务 ${done}/${total} 完成`,
        state: tr.running ? "active" : tr.status === "completed" ? "done" : tr.status === "failed" ? "fail" : "pending",
      };
      const modStep: Step = {
        label: filesCount > 0 ? `修改 ${filesCount} 个文件` : anyRunningTask ? "正在修改文件" : "修改文件",
        state: filesCount > 0 ? "done" : anyRunningTask ? "active" : "pending",
      };
      let verifyStep: Step;
      if (v) {
        if (v.outcome === "passed") verifyStep = { label: `${v.level} 验证通过`, state: "done" };
        else if (v.outcome === "failed") verifyStep = { label: `${v.level} 验证失败`, state: "fail" };
        else verifyStep = { label: `${v.level} 验证${outcomeLabel(v.outcome)}`, state: "pending" };
      } else {
        verifyStep = { label: tr.running ? "等待运行验证" : "运行验证", state: "pending" };
      }
      return [taskStep, modStep, verifyStep];
    }
    const lv = s.live();
    const busy = s.busy();
    const hasRun = !!s.runMeta() || s.turns().length > 0;
    if (!hasRun && !busy) {
      return [
        { label: "探索相关代码", state: "pending" },
        { label: "修改文件", state: "pending" },
        { label: "运行验证", state: "pending" },
      ];
    }
    const tools = lv ? lv.tools : [];
    const runningTool = tools.find((t) => t.state === "running");
    const filesCount = filesList().length;
    const modifiedCell: Step["state"] = filesCount > 0 ? "done" : busy && runningTool && (runningTool.name === "write_file" || runningTool.name === "edit_file") ? "active" : "pending";
    const v = latestVerification();
    const knownTools = lv ? lv.tools.length : (s.report() ? s.report()!.tool_calls : 0);
    const exploreState: Step["state"] = busy
      ? knownTools === 0 && !lv?.text
        ? "active"
        : "done"
      : knownTools > 0 || s.files().length > 0
        ? "done"
        : s.runMeta()?.status === "failed"
          ? "fail"
          : "pending";
    let verifyStep: Step;
    if (v) {
      if (v.outcome === "passed") verifyStep = { label: `${v.level} 验证通过`, state: "done" };
      else if (v.outcome === "failed") verifyStep = { label: `${v.level} 验证失败`, state: "fail" };
      else verifyStep = { label: `${v.level} 验证${outcomeLabel(v.outcome)}`, state: "pending" };
    } else {
      verifyStep = { label: busy ? "等待运行验证" : "运行验证", state: "pending" };
    }
    return [
      { label: busy && tools.length === 0 ? "正在理解任务与检查项目" : "探索相关代码", state: exploreState },
      { label: filesCount > 0 ? `修改 ${filesCount} 个文件` : modifiedCell === "active" ? "正在修改文件" : "修改文件", state: modifiedCell },
      verifyStep,
    ];
  };

  const status = () => {
    const tr = s.teamRun();
    if (tr) {
      if (tr.running && tr.tasks.some((t) => (t.pendingApprovals || []).length > 0)) return "waiting_approval";
      return tr.status;
    }
    if (s.live() && s.live()!.pendingApproval) return "waiting_approval";
    if (s.busy()) return "executing";
    if (s.selectedRun()) return s.runMeta()?.status || "completed";
    return "idle";
  };

  const durationMs = () => {
    const tr = s.teamRun();
    if (tr) return tr.elapsedMs;
    const lv = s.live();
    if (lv) return lv.elapsedMs;
    const rep = s.report();
    if (rep && rep.wall_time_ms > 0) return rep.wall_time_ms;
    const meta = s.runMeta();
    if (meta && meta.createdAt && meta.updatedAt) return Math.max(0, meta.updatedAt - meta.createdAt);
    return 0;
  };

  const toolCount = () => {
    const tr = s.teamRun();
    if (tr) {
      const n = tr.tasks.reduce((sum, t) => sum + (t.tools ? t.tools.length : 0), 0);
      if (n > 0) return n;
      return s.report() ? s.report()!.tool_calls : 0;
    }
    const lv = s.live();
    if (lv) return lv.tools.length;
    const rep = s.report();
    if (rep) return rep.tool_calls;
    return 0;
  };

  const tokenCount = () => {
    const tr = s.teamRun();
    if (tr) {
      return tr.tasks.reduce((sum, t) => sum + (t.usage ? t.usage.total : 0), 0);
    }
    const lv = s.live();
    if (lv) return lv.usage.total;
    const u = s.usage();
    return u ? u.total : 0;
  };

  const fileCount = () => {
    const tr = s.teamRun();
    if (tr) {
      const n = filesList().length;
      return n > 0 ? n : (s.report() ? s.report()!.files_changed : 0);
    }
    const lv = s.live();
    if (lv) return filesList().length;
    const rep = s.report();
    return rep ? rep.files_changed : filesList().length;
  };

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
              label={status() === "idle" ? "空闲" : statusLabel(status())}
              tone={status() === "idle" ? "default" : statusTone(status())}
            />
          </View>

          <Section title="执行步骤">
            <View class="flex-col gap-1.5">
              <Each of={steps()} key={(step) => step.label}>
                {(step) => <StepRow step={() => step()} />}
              </Each>
            </View>
          </Section>

          <Section title="修改文件">
            <If when={filesList().length === 0}>
              <Text class="text-[12px] text-muted-foreground">暂无修改</Text>
            </If>
            <Each of={filesList()} key={(f) => f.path}>
              {(f) => (
                <View class="flex-row items-center gap-[7px] py-[5px]">
                  <View class="rounded-[4px] bg-success-weak px-[5px] py-[1px]">
                    <Text class="text-success" style={{ fontSize: 10, fontWeight: 550 }}>
                      {f().tool === "write_file" ? "A" : "M"}
                    </Text>
                  </View>
                  <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{f().path}</Text>
                </View>
              )}
            </Each>
          </Section>

          <Section title="度量和成本">
            <View class="grid grid-cols-2 gap-2">
              <Metric value={() => formatDuration(durationMs())} label="实际耗时" />
              <Metric value={() => String(toolCount())} label="工具调用" />
              <Metric value={() => formatTokens(tokenCount())} label="Tokens" />
              <Metric value={() => String(fileCount())} label="修改文件" />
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
