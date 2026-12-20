import { Scroll, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import { normalizeTeamPlan } from "../store";
import type { AppState } from "../store";
import type { TeamRunState, TeamTaskState, VerificationItem } from "../types";
import { formatDuration, formatTokens, statusLabel, statusTone, toolIcon } from "../ui/format";
import { Btn, Chip, FormSelect } from "../ui/primitives";
import { VerificationCard } from "../ui/cards";

const inputClass =
  "rounded-[8px] border border-border-strong bg-surface px-2.5 text-[13px] text-foreground placeholder:text-faint focus:border-primary";

function teamTaskLabel(status: string): string {
  switch (status) {
    case "pending":
    case "ready":
    case "waiting_resources": return "等待中";
    case "waiting_approval": return "待审批";
    case "running": return "执行中";
    case "verifying": return "验证中";
    case "succeeded": return "已完成";
    case "failed": return "失败";
    case "cancelled": return "已取消";
    case "blocked": return "已阻塞";
    case "skipped": return "已跳过";
    default: return status || "等待中";
  }
}

function teamTaskTone(status: string): "success" | "danger" | "warning" | "accent" | "default" {
  if (status === "succeeded") return "success";
  if (status === "failed") return "danger";
  if (status === "running" || status === "verifying") return "accent";
  if (status === "waiting_approval" || status === "blocked" || status === "cancelled") return "warning";
  return "default";
}

function depTone(status: string | undefined): "success" | "danger" | "warning" | "accent" | "default" {
  if (!status) return "default";
  if (status === "succeeded") return "success";
  if (status === "failed") return "danger";
  if (status === "running" || status === "verifying") return "accent";
  if (status === "waiting_approval" || status === "blocked") return "warning";
  return "default";
}

function TeamTaskCard(props: {
  s: AppState;
  task: () => TeamTaskState;
  allTasks: () => TeamTaskState[];
  collapsed: () => boolean;
  onToggle: () => void;
}) {
  const t = () => props.task();
  const pending = () => t().pendingApprovals || [];
  const status = () => (pending().length > 0 && t().status !== "succeeded" && t().status !== "failed" ? "waiting_approval" : t().status);
  const active = () => {
    const st = status();
    return st === "running" || st === "verifying" || st === "waiting_approval";
  };
  const displayText = () => t().text || t().summary || "";
  const depStatus = (dep: string) => {
    const found = (props.allTasks() || []).find((x) => x.localId === dep);
    return found ? found.status : undefined;
  };
  const glyphCls = () => {
    const st = status();
    if (st === "succeeded") return "bg-success border border-success text-primary-foreground";
    if (st === "failed") return "bg-danger border border-danger text-primary-foreground";
    if (st === "running" || st === "verifying") return "bg-accent-weak border border-primary text-primary";
    if (st === "waiting_approval" || st === "blocked") return "bg-warning-weak border border-warning text-warning";
    if (st === "cancelled") return "bg-surface-2 border border-border-strong text-muted-foreground";
    return "border border-border-strong text-muted-foreground";
  };
  return (
    <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
      <View
        class="flex-row items-center gap-2 px-3.5 py-3 transition duration-150 hover:bg-surface-2"
        role="button"
        accessibilityLabel={`任务 ${t().localId}`}
        onPress={() => props.onToggle()}
      >
        <View class={glyphCls() + " items-center justify-center rounded-full"} style={{ width: 18, height: 18, flexShrink: 0 }}>
          <If when={status() === "succeeded"}>
            <Icon name="check" size={11} />
          </If>
          <If when={status() === "failed" || status() === "cancelled"}>
            <Icon name="x" size={11} />
          </If>
          <If when={status() === "running" || status() === "verifying"}>
            <View class="animate-spin">
              <Icon name="loader-circle" size={11} />
            </View>
          </If>
          <If when={status() === "waiting_approval"}>
            <Icon name="shield-check" size={11} />
          </If>
          <If when={status() === "blocked"}>
            <Icon name="circle-alert" size={11} />
          </If>
        </View>
        <Text class="font-mono text-[11.5px] text-muted-foreground">{t().localId}</Text>
        <Text class="text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>{t().objective}</Text>
        <If when={t().kind && t().kind !== "implement"}>
          <Chip label={t().kind} />
        </If>
        <Chip label={teamTaskLabel(status())} tone={teamTaskTone(status())} />
        <If when={t().durationMs > 0}>
          <Text class="text-[11px] text-muted-foreground">{formatDuration(t().durationMs)}</Text>
        </If>
        <If when={(t().usage ? t().usage.total : 0) > 0}>
          <Text class="text-[11px] text-muted-foreground">{formatTokens(t().usage.total)}</Text>
        </If>
        <View class="text-muted-foreground">
          <Icon name={props.collapsed() ? "chevron-right" : "chevron-down"} size={13} />
        </View>
      </View>

      <If when={!props.collapsed()}>
        <View class="flex-col gap-2 border-t border-border px-3.5 py-3">
          <If when={(t().dependsOn || []).length > 0}>
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <Text class="text-[11.5px] text-muted-foreground">依赖</Text>
              <Each of={t().dependsOn || []} key="index">
                {(dep) => <Chip label={dep()} tone={depTone(depStatus(dep()))} />}
              </Each>
            </View>
          </If>
          <If when={(t().writeScope || []).length > 0 || (t().resources || []).length > 0}>
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <If when={(t().writeScope || []).length > 0}>
                <Text class="text-[11.5px] text-muted-foreground">写入范围</Text>
                <Each of={t().writeScope || []} key="index">
                  {(scope) => <Text class="font-mono text-[11px] text-muted-foreground">{scope()}</Text>}
                </Each>
              </If>
              <If when={(t().resources || []).length > 0}>
                <Text class="text-[11.5px] text-muted-foreground">资源</Text>
                <Each of={t().resources || []} key="index">
                  {(res) => <Chip label={res()} />}
                </Each>
              </If>
            </View>
          </If>

          <Each of={pending()} key={(p) => p.id}>
            {(approval) => (
              <View class="flex-col gap-1.5 rounded-[8px] border border-warning bg-warning-weak px-3 py-2.5">
                <View class="flex-row items-center gap-1.5">
                  <View class="text-warning">
                    <Icon name="shield-check" size={14} />
                  </View>
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>需要审批</Text>
                  <Chip label="等待确认" tone="warning" />
                </View>
                <Text class="text-[12.5px] text-foreground">{approval().summary}</Text>
                <If when={approval().path !== ""}>
                  <Text class="font-mono text-[11.5px] text-muted-foreground">{approval().path}</Text>
                </If>
                <View class="flex-row items-center gap-2 pt-0.5">
                  <Btn variant="primary" onPress={() => void props.s.approve(approval().id, true)}>
                    <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>批准并运行</Text>
                  </Btn>
                  <Btn onPress={() => void props.s.approve(approval().id, false)}>
                    <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>拒绝</Text>
                  </Btn>
                </View>
              </View>
            )}
          </Each>

          <If when={(t().tools || []).length > 0}>
            <View class="flex-col gap-[3px]">
              <Each of={t().tools || []} key={(tool, i) => tool.id || tool.name + ":" + i}>
                {(tool) => (
                  <View class="flex-row items-center gap-1.5">
                    <View class="text-muted-foreground">
                      <Icon name={toolIcon(tool().name)} size={12} />
                    </View>
                    <Text class="font-mono text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>{tool().name}</Text>
                    <Text class="font-mono text-[11.5px] text-muted-foreground flex-1 truncate">{tool().arg}</Text>
                    <If when={tool().state === "running"}>
                      <View class="animate-spin text-muted-foreground">
                        <Icon name="loader-circle" size={11} />
                      </View>
                    </If>
                    <If when={tool().state === "done"}>
                      <View class="text-success">
                        <Icon name="check" size={11} />
                      </View>
                    </If>
                    <If when={tool().state === "failed"}>
                      <View class="text-danger">
                        <Icon name="circle-alert" size={11} />
                      </View>
                    </If>
                    <If when={tool().durationMs > 0}>
                      <Text class="text-[10.5px] text-muted-foreground">{formatDuration(tool().durationMs)}</Text>
                    </If>
                  </View>
                )}
              </Each>
            </View>
          </If>

          <If when={active()}>
            <If when={displayText() === "" && (t().tools || []).length === 0}>
              <Text class="text-[13px] text-muted-foreground" style={{ lineHeight: 21.5 }}>
                Agent 正在处理任务…
                <Text class="text-primary animate-pulse">▍</Text>
              </Text>
            </If>
            <If when={displayText() !== ""}>
              <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 20 }}>
                {displayText()}
                <Text class="text-primary animate-pulse">▍</Text>
              </Text>
            </If>
          </If>
          <If when={!active()}>
            <If when={displayText() !== ""}>
              <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 20 }}>{displayText()}</Text>
            </If>
            <If when={status() === "succeeded" && displayText() === ""}>
              <Text class="text-[12px] text-muted-foreground">任务已完成（无摘要）</Text>
            </If>
          </If>

          <If when={t().error !== null}>
            <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
              <Text class="text-[12px] text-danger">{t().error || ""}</Text>
            </View>
          </If>
        </View>
      </If>
    </View>
  );
}

function TeamSetup(props: { s: AppState }) {
  const s = props.s;
  const editOpen = signal(false);
  const editText = signal("");
  const editError = signal("");

  const openEdit = () => {
    const p = s.teamPlan();
    if (!p) return;
    if (!editOpen()) editText.set(JSON.stringify(p, null, 2));
    editError.set("");
    editOpen.update((v) => !v);
  };

  const applyEdit = () => {
    try {
      const parsed = JSON.parse(editText());
      const plan = normalizeTeamPlan(parsed);
      if (!plan || plan.tasks.length === 0) {
        editError.set("计划需要包含至少 1 个任务");
        return;
      }
      s.teamPlan.set(plan);
      editError.set("");
      editOpen.set(false);
    } catch (err) {
      editError.set("JSON 解析失败: " + String(err));
    }
  };

  const modelDisplay = () => {
    const mv = s.model();
    if (!mv || mv === "auto") return "Auto · 首个可用";
    const found = s.models().find((m) => `${m.provider}::${m.id}` === mv);
    return found ? `${found.provider} / ${found.id}` : mv.replace("::", " / ");
  };
  const approvalLabel = () => {
    const p = s.settings().approvalPolicy;
    if (p === "ask") return "每次写入前询问";
    if (p === "readonly") return "只读模式";
    return "项目内自动允许写入";
  };
  const plan = () => s.teamPlan();
  const tasks = () => (plan() ? plan()!.tasks : []);

  return (
    <View class="flex-col gap-3">
      <If when={s.project() === null}>
        <View class="items-center pt-16">
          <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有打开项目</Text>
          <Text class="text-[13px] text-muted-foreground pt-1.5">先在顶部选择项目，再让团队拆分任务并行执行。</Text>
        </View>
      </If>

      <If when={s.project() !== null}>
        <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="flex-row items-center gap-2">
            <View class="text-accent">
              <Icon name="git-branch" size={15} />
            </View>
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>让团队拆分并并行完成任务</Text>
          </View>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            描述目标后，规划 Agent 会拆成带依赖关系的任务图；确认计划后，Forge 会按依赖和写入范围并发调度多个 Agent，各自在独立上下文中工作。
          </Text>
          <Input
            value={s.teamGoal()}
            onChange={(e) => s.teamGoal.set(e.value)}
            placeholder="例如：为订单模块补充取消功能，包含接口、后端与测试"
            accessibilityLabel="团队目标"
            testID="team-goal"
            multiline
            class={inputClass}
            style={{ minHeight: 64, maxHeight: 140, paddingVertical: 8, lineHeight: 20 }}
          />
          <View class="flex-row items-center gap-2">
            <Btn
              variant="primary"
              disabled={s.teamPlanning() || s.teamGoal().trim() === ""}
              onPress={() => void s.generateTeamPlan()}
              testID="team-generate"
            >
              <If
                when={s.teamPlanning()}
                else={<Icon name="list" size={12} />}
              >
                <View class="animate-spin">
                  <Icon name="loader-circle" size={12} />
                </View>
              </If>
              <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.teamPlanning() ? "规划中…" : "生成团队计划"}
              </Text>
            </Btn>
            <Text class="text-[11px] text-faint flex-1">模型：{modelDisplay()}</Text>
          </View>
          <If when={s.teamPlanning()}>
            <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
              <View class="animate-spin text-accent">
                <Icon name="loader-circle" size={13} />
              </View>
              <Text class="text-[12px] text-muted-foreground">规划 Agent 正在阅读项目并拆分任务，通常需要几秒到半分钟…</Text>
            </View>
          </If>
        </View>

        <If when={plan() === null && !s.teamPlanning()}>
          <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface-2 px-3.5 py-3">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>流程</Text>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 19 }}>
              1. 描述目标，生成带依赖关系与写入范围的任务计划{"\n"}
              2. 审阅任务、并行度与验证级别，也可以直接编辑 JSON{"\n"}
              3. 启动团队：独立 Agent 并行执行，实时查看每个任务的输出、工具调用与审批
            </Text>
            <Text class="text-[11.5px] text-faint" style={{ lineHeight: 17 }}>
              提示：也可以在对话中让 Agent 提交计划，再点击计划卡片上的「以团队执行」。
            </Text>
          </View>
        </If>

        <If when={plan() !== null}>
          <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
            <View class="flex-row items-center gap-2 border-b border-border px-3.5 py-3">
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>执行计划</Text>
              <Chip
                label={`Team · ${s.teamMaxAgents()} agents · ${tasks().length} 个任务${s.teamVerifyLevel() !== "none" ? " · " + s.teamVerifyLevel() : ""}`}
                tone="accent"
              />
              <View class="flex-1" />
              <Btn variant="pill" onPress={openEdit} testID="team-edit-json">
                <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
                  {editOpen() ? "收起 JSON" : "编辑 JSON"}
                </Text>
              </Btn>
              <Btn
                variant="pill"
                disabled={s.teamPlanning() || s.teamGoal().trim() === ""}
                onPress={() => void s.generateTeamPlan()}
              >
                <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>重新生成</Text>
              </Btn>
            </View>
            <View class="flex-col gap-2.5 px-3.5 py-3">
              <If when={(plan()?.objective || "") !== ""}>
                <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>{plan()!.objective}</Text>
              </If>
              <If when={(plan()?.acceptanceCriteria || []).length > 0}>
                <View class="flex-col gap-[2px]">
                  <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>验收标准</Text>
                  <Each of={plan()?.acceptanceCriteria || []} key={(a) => a.id}>
                    {(ac) => (
                      <Text class="text-[11.5px] text-muted-foreground">{ac().id}: {ac().description}</Text>
                    )}
                  </Each>
                </View>
              </If>
              <Each of={tasks()} key={(t) => t.id}>
                {(task, index) => (
                  <View class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface-2 px-3 py-2.5">
                    <View class="flex-row items-center gap-2">
                      <Text class="text-[12px] text-muted-foreground">{index() + 1}.</Text>
                      <Text class="text-[13px] text-foreground flex-1" style={{ fontWeight: 550 }}>{task().objective}</Text>
                      <Chip label={task().kind} />
                      <Chip label={task().id} />
                    </View>
                    <If when={(task().dependsOn || []).length > 0}>
                      <View class="flex-row items-center gap-1.5 flex-wrap">
                        <Text class="text-[11.5px] text-muted-foreground">依赖</Text>
                        <Each of={task().dependsOn || []} key="index">
                          {(dep) => <Chip label={dep()} />}
                        </Each>
                      </View>
                    </If>
                    <If when={(task().writeScope || []).length > 0}>
                      <View class="flex-row items-center gap-1.5 flex-wrap">
                        <Text class="text-[11.5px] text-muted-foreground">写入范围</Text>
                        <Each of={task().writeScope || []} key="index">
                          {(scope) => <Text class="font-mono text-[11px] text-muted-foreground">{scope()}</Text>}
                        </Each>
                      </View>
                    </If>
                    <If when={(task().writeScope || []).length === 0}>
                      <Text class="text-[11.5px] text-faint">只读任务（不会写入文件）</Text>
                    </If>
                  </View>
                )}
              </Each>

              <If when={editOpen()}>
                <View class="flex-col gap-1.5 pt-1">
                  <Text class="text-[11.5px] text-muted-foreground">
                    {"JSON：objective / acceptanceCriteria / tasks[{id, objective, dependsOn, kind, writeScope, resources}]"}
                  </Text>
                  <Input
                    value={editText()}
                    onChange={(e) => {
                      editText.set(e.value);
                      editError.set("");
                    }}
                    accessibilityLabel="计划 JSON"
                    testID="team-plan-json"
                    multiline
                    class={inputClass + " font-mono text-[11.5px]"}
                    style={{ minHeight: 180, maxHeight: 340, paddingVertical: 8, lineHeight: 17 }}
                  />
                  <If when={editError() !== ""}>
                    <Text class="text-[11.5px] text-danger">{editError()}</Text>
                  </If>
                  <View class="flex-row items-center gap-2">
                    <Btn variant="primary" onPress={applyEdit} testID="team-apply-json">
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>应用 JSON</Text>
                    </Btn>
                  </View>
                </View>
              </If>
            </View>
          </View>

          <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>执行设置</Text>
            <View class="flex-row items-end gap-3 flex-wrap">
              <View class="flex-col gap-[5px]" style={{ width: 130 }}>
                <Text class="text-[11.5px] text-muted-foreground">并行 Agent 上限</Text>
                <FormSelect
                  value={s.teamMaxAgents()}
                  items={[
                    { value: "1", title: "1 个 Agent" },
                    { value: "2", title: "2 个 Agent" },
                    { value: "3", title: "3 个 Agent" },
                    { value: "4", title: "4 个 Agent" },
                  ]}
                  onChange={(v) => s.teamMaxAgents.set(v)}
                  accessibilityLabel="并行 Agent 上限"
                  testID="team-max-agents"
                />
              </View>
              <View class="flex-col gap-[5px]" style={{ width: 160 }}>
                <Text class="text-[11.5px] text-muted-foreground">全部完成后验证</Text>
                <FormSelect
                  value={s.teamVerifyLevel()}
                  items={[
                    { value: "none", title: "不自动验证" },
                    { value: "L1", title: "L1 · 类型与 lint" },
                    { value: "L2", title: "L2 · 定向测试" },
                    { value: "L3", title: "L3 · 全量测试" },
                    { value: "L4", title: "L4 · 集成测试" },
                    { value: "L5", title: "L5 · 完整验证" },
                  ]}
                  onChange={(v) => s.teamVerifyLevel.set(v)}
                  accessibilityLabel="全部完成后验证"
                  testID="team-verify-level"
                />
              </View>
              <View class="flex-col gap-[5px] flex-1" style={{ minWidth: 180 }}>
                <Text class="text-[11.5px] text-muted-foreground">当前模型与审批策略</Text>
                <View class="flex-row items-center gap-1.5 flex-wrap">
                  <Chip label={modelDisplay()} />
                  <Chip label={approvalLabel()} />
                </View>
              </View>
            </View>
            <View class="flex-row items-center gap-2 pt-0.5">
              <Btn variant="primary" disabled={tasks().length === 0} onPress={() => void s.startTeam()} testID="team-start">
                <Icon name="play" size={12} />
                <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>启动团队</Text>
              </Btn>
              <Btn onPress={() => s.resetTeamForm()} testID="team-clear">
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>清空</Text>
              </Btn>
              <Text class="text-[11px] text-faint flex-1">
                最多 {s.teamMaxAgents()} 个 Agent 并行；相同写入范围的任务会自动串行。
              </Text>
            </View>
          </View>
        </If>
      </If>
    </View>
  );
}

function TeamRunView(props: { s: AppState }) {
  const s = props.s;
  const tr = () => s.teamRun() as TeamRunState;
  const tasks = () => tr().tasks || [];
  const done = () => tasks().filter((t) => t.status === "succeeded").length;
  const failedCount = () => tasks().filter((t) => t.status === "failed" || t.status === "blocked").length;
  const progressPct = (): `${number}%` => {
    if (tasks().length === 0) return "0%";
    const finished = tasks().filter((t) => t.status === "succeeded" || t.status === "failed" || t.status === "cancelled" || t.status === "blocked").length;
    return `${Math.round((finished / tasks().length) * 100)}%` as `${number}%`;
  };
  const statusCls = () => statusTone(tr().status);
  const taskKey = (task: TeamTaskState) => tr().runId + ":" + (task.taskId || task.localId);
  const collapsed = signal<Record<string, boolean>>({});
  const toggle = (key: string) => collapsed.update((m) => ({ ...m, [key]: !m[key] }));

  return (
    <View class="flex-col gap-3">
      <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
        <View class="flex-row items-center gap-2">
          <View class="text-accent">
            <Icon name="git-branch" size={15} />
          </View>
          <Text class="text-[13.5px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
            {tr().objective || "团队任务"}
          </Text>
          <Chip label={statusLabel(tr().status)} tone={statusCls()} />
        </View>
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Chip label={`Run ${tr().runId.slice(0, 8)}`} />
          <Chip label={`${tr().maxAgents} 个 Agent 上限`} />
          <Chip label={tr().model ? `模型 ${tr().model}` : "模型 Auto"} />
          <If when={tr().verifyLevel !== null}>
            <Chip label={`验证 ${tr().verifyLevel}`} tone="accent" />
          </If>
          <Text class="text-[11.5px] text-muted-foreground pl-1">
            {formatDuration(tr().elapsedMs)}
          </Text>
        </View>
        <View class="flex-row items-center gap-2">
          <Text class="text-[11.5px] text-muted-foreground">
            {tr().running ? `${done()} / ${tasks().length} 任务完成` : `${done()} / ${tasks().length} 任务成功${failedCount() > 0 ? ` · ${failedCount()} 个未成功` : ""}`}
          </Text>
          <View class="flex-1 rounded-full bg-surface-2 overflow-hidden" style={{ height: 6 }}>
            <View
              class={"rounded-full " + (tr().status === "failed" ? "bg-danger" : "bg-primary")}
              style={{ height: 6, width: progressPct() }}
            />
          </View>
        </View>
        <If when={tr().error !== null}>
          <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
            <Text class="text-[12px] text-danger">{tr().error || ""}</Text>
          </View>
        </If>
        <If when={tr().running}>
          <Text class="text-[11px] text-faint">
            并行 Agent 会按依赖与写入范围自动调度；有任务需要审批时，会显示在对应任务卡片中。
          </Text>
        </If>
      </View>

      <Each of={tasks()} key={(task) => taskKey(task)}>
        {(task) => {
          const key = () => taskKey(task());
          return (
            <TeamTaskCard
              s={s}
              task={() => task()}
              allTasks={() => tasks()}
              collapsed={() => !!collapsed()[key()]}
              onToggle={() => toggle(key())}
            />
          );
        }}
      </Each>

      <If when={tr().verification !== null}>
        <VerificationCard item={() => tr().verification as VerificationItem} />
      </If>

      <If when={!tr().running && s.files().length > 0}>
        <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
          <View class="flex-row items-center gap-2 border-b border-border px-3.5 py-2.5">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>修改的文件</Text>
            <Chip label={`${s.files().length} 个文件`} />
          </View>
          <View class="flex-col px-3.5 py-2">
            <Each of={s.files()} key={(f) => f.path}>
              {(f) => (
                <View class="flex-row items-center gap-[7px] py-[4px]">
                  <View class="rounded-[4px] bg-success-weak px-[5px] py-[1px]">
                    <Text class="text-success" style={{ fontSize: 10, fontWeight: 550 }}>
                      {f().tool === "write_file" ? "A" : "M"}
                    </Text>
                  </View>
                  <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{f().path}</Text>
                </View>
              )}
            </Each>
          </View>
        </View>
      </If>
    </View>
  );
}

export function TeamView(props: { state: AppState }) {
  const s = props.state;
  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 44, flexShrink: 0 }}>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>团队</Text>
        <If when={s.teamRun() !== null}>
          <Chip label={`Team · ${(s.teamRun() as TeamRunState).tasks.length} 个任务`} tone="accent" />
          <Chip
            label={statusLabel((s.teamRun() as TeamRunState).status)}
            tone={statusTone((s.teamRun() as TeamRunState).status)}
          />
        </If>
        <If when={s.teamPlanning()}>
          <Chip label="正在规划" tone="accent" />
        </If>
        <View class="flex-1" />
        <If when={s.teamRun() !== null && !(s.teamRun() as TeamRunState).running}>
          <Btn variant="pill" onPress={() => s.resetTeamForm()} testID="team-new">
            <Icon name="plus" size={12} />
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>新团队任务</Text>
          </Btn>
        </If>
        <If when={s.teamRun() !== null && (s.teamRun() as TeamRunState).running}>
          <Btn variant="danger" onPress={() => void s.cancelTeam()} testID="team-stop">
            <Icon name="square" size={11} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>停止团队</Text>
          </Btn>
        </If>
      </View>

      <If when={s.notice() !== ""}>
        <View class="flex-row items-center gap-1.5 border-b border-border bg-surface-2 px-4 py-1.5">
          <View class="text-muted-foreground">
            <Icon name="circle-alert" size={12} />
          </View>
          <Text class="text-[11.5px] text-muted-foreground">{s.notice()}</Text>
        </View>
      </If>

      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View
          class="flex-col"
          style={{ width: "100%", maxWidth: 860, alignSelf: "center", paddingLeft: 16, paddingRight: 16, paddingTop: 20, paddingBottom: 24 }}
        >
          <If when={s.teamRun() !== null} else={<TeamSetup s={s} />}>
            <TeamRunView s={s} />
          </If>
        </View>
      </Scroll>
    </View>
  );
}
