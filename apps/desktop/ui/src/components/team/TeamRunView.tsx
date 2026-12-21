import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { TeamRunState, TeamTaskState, VerificationItem } from "../../types";
import { formatDuration, statusLabel, statusTone } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { VerificationCard } from "../../ui/cards";
import { TeamTaskCard } from "./TeamTaskCard";

/** 团队运行视图：进度摘要、任务列表、验证结果与修改文件。 */
export function TeamRunView(props: { s: AppState }) {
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
  const linkCandidates = () => {
    const rid = s.teamRunId() || tr().runId;
    return s.filteredTasks().filter((task) => !task.runIds.includes(rid));
  };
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

      <If when={!tr().running && linkCandidates().length > 0}>
        <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <Text class="text-[11.5px] text-muted-foreground">
            这是一个独立团队任务，可归并到已有对话，后续继续在原任务中查看和执行：
          </Text>
          <View class="flex-row flex-wrap gap-1.5">
            <Each of={linkCandidates()} key={(task) => task.id}>
              {(task) => (
                <Btn
                  variant="pill"
                  onPress={() => void s.linkTeamRun(task().id)}
                  testID={"team-link-" + task().id}
                >
                  <Text class="text-[11.5px] text-foreground">归并到「{task().title}」</Text>
                </Btn>
              )}
            </Each>
          </View>
        </View>
      </If>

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
                <View
                  class={
                    "flex-row items-center gap-[7px] rounded-[6px] px-1.5 py-[4px] transition duration-150 " +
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
          </View>
        </View>
      </If>
    </View>
  );
}
