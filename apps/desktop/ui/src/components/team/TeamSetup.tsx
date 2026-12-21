import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import { AGENT_OPTIONS, TEAM_VERIFY_OPTIONS } from "../../lib/options";
import type { AppState } from "../../store";
import { modelLabel } from "../../ui/format";
import { Btn, Chip, FormSelect, inputClass } from "../../ui/primitives";
import { ApprovalPolicyPopover } from "../ApprovalPolicyPopover";
import { TeamPlanPreview } from "./TeamPlanPreview";

/** 团队任务设置：目标输入、计划生成/审阅与执行参数。 */
export function TeamSetup(props: { s: AppState }) {
  const s = props.s;
  const planOpen = signal(false);
  const plan = () => s.teamPlan();
  const tasks = () => (plan() ? plan()!.tasks : []);
  const modelDisplay = () => modelLabel(s.settings().model || "auto", s.models());

  return (
    <View class="flex-col gap-3">
      <If when={s.project() === null}>
        <View class="items-center pt-16">
          <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有打开项目</Text>
          <Text class="text-[13px] text-muted-foreground pt-1.5">先在对话框或顶部选择项目，再让团队拆分任务并行执行。</Text>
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
          <TeamPlanPreview s={s} />

          <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>执行设置</Text>
            <View class="flex-row items-end gap-3 flex-wrap">
              <View class="flex-col gap-[5px]" style={{ width: 130 }}>
                <Text class="text-[11.5px] text-muted-foreground">并行 Agent 上限</Text>
                <FormSelect
                  value={s.teamMaxAgents()}
                  items={AGENT_OPTIONS}
                  onChange={(v) => s.teamMaxAgents.set(v)}
                  accessibilityLabel="并行 Agent 上限"
                  testID="team-max-agents"
                />
              </View>
              <View class="flex-col gap-[5px]" style={{ width: 160 }}>
                <Text class="text-[11.5px] text-muted-foreground">全部完成后验证</Text>
                <FormSelect
                  value={s.teamVerifyLevel()}
                  items={TEAM_VERIFY_OPTIONS}
                  onChange={(v) => s.teamVerifyLevel.set(v)}
                  accessibilityLabel="全部完成后验证"
                  testID="team-verify-level"
                />
              </View>
              <View class="flex-col gap-[5px] flex-1" style={{ minWidth: 180 }}>
                <Text class="text-[11.5px] text-muted-foreground">当前模型与审批策略</Text>
                <View class="flex-row items-center gap-1.5 flex-wrap">
                  <Chip label={modelDisplay()} />
                  <ApprovalPolicyPopover
                    value={s.teamApprovalPolicy()}
                    onChange={(v) => s.teamApprovalPolicy.set(v)}
                    open={planOpen}
                    setOpen={planOpen.set}
                    testID="team-approval-policy"
                  />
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
