import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { normalizeTeamPlan } from "../../lib/teamPlan";
import type { AppState } from "../../store";
import { Btn, Chip, inputClass } from "../../ui/primitives";

/** 团队计划预览：任务、验收标准、依赖、写入范围，以及 JSON 编辑。 */
export function TeamPlanPreview(props: { s: AppState }) {
  const s = props.s;
  const editOpen = signal(false);
  const editText = signal("");
  const editError = signal("");

  const plan = () => s.teamPlan();
  const tasks = () => (plan() ? plan()!.tasks : []);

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

  return (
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
        <If when={(plan()?.contracts || []).length > 0}>
          <View class="flex-col gap-[2px]">
            <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>契约</Text>
            <Each of={plan()?.contracts || []} key={(c) => c.id}>
              {(c) => (
                <Text class="text-[11.5px] text-muted-foreground">
                  {`${c().id}${c().owner ? " · owner " + c().owner : ""}${c().frozen ? " · frozen" : ""}${(c().paths || []).length > 0 ? " · " + (c().paths || []).join(", ") : ""}`}
                </Text>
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
                <If when={!!task().agent}>
                  <Chip label={task().agent || ""} tone="accent" />
                </If>
                <If when={task().isolation && task().isolation !== "layerfs"}>
                  <Chip label={task().isolation} />
                </If>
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
              <If when={(task().consumes || []).length > 0}>
                <View class="flex-row items-center gap-1.5 flex-wrap">
                  <Text class="text-[11.5px] text-muted-foreground">契约</Text>
                  <Each of={task().consumes || []} key="index">
                    {(cid) => <Chip label={cid()} />}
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
              {"JSON：objective / acceptanceCriteria / contracts[{id, owner, version, paths, frozen, consumers}] / tasks[{id, objective, dependsOn, skills, kind, writeScope, resources, isolation (layerfs|shared), acceptanceIds, agent, consumes}]"}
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
  );
}
