import { Text, View } from "nsh";
import { AGENT_OPTIONS, TEAM_VERIFY_OPTIONS } from "../../lib/options";
import type { AppState } from "../../store";
import { modelLabel, thinkingLevelLabel } from "../../ui/format";
import { Chip, Field, FormSelect } from "../../ui/primitives";
import type { SettingsDraft } from "./draft";
import { Divider, InfoBox, Section } from "./parts";

export function TeamTab(props: { s: AppState; draft: SettingsDraft }) {
  const s = props.s;
  const d = props.draft;
  const modelDisplay = () => modelLabel(s.settings().model || "auto", s.models());
  const thinkingDisplay = () => thinkingLevelLabel(s.settings().thinkingLevel);

  return (
    <View class="flex-col gap-4">
      <Section title="团队执行默认值" icon="git-branch" description="新生成的团队计划会默认带上这些参数；每次启动前仍可在团队页临时修改。">
        <Field label="默认并行 Agent 上限">
          <FormSelect
            value={d.teamAgents()}
            items={AGENT_OPTIONS}
            onChange={(v) => d.teamAgents.set(v)}
            accessibilityLabel="默认并行 Agent 上限"
            testID="settings-team-agents"
          />
        </Field>
        <Field label="全部任务完成后自动验证">
          <FormSelect
            value={d.teamVerify()}
            items={TEAM_VERIFY_OPTIONS}
            onChange={(v) => d.teamVerify.set(v)}
            accessibilityLabel="全部任务完成后自动验证"
            testID="settings-team-verify"
          />
        </Field>
        <Field label="每个写任务完成后自动验证">
          <FormSelect
            value={d.teamVerifyNodes()}
            items={TEAM_VERIFY_OPTIONS}
            onChange={(v) => d.teamVerifyNodes.set(v)}
            accessibilityLabel="每个写任务完成后自动验证"
            testID="settings-team-verify-nodes"
          />
        </Field>
      </Section>
      <Divider />
      <Section title="当前上下文">
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Chip label={`模型 ${modelDisplay()}`} tone="accent" />
          <Chip label={`思考 ${thinkingDisplay()}`} />
        </View>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            团队任务默认在独立 LayerFS 分支工作区执行；相同写入范围的任务会自动串行；每任务验证在合并前运行（shift-left），验证等级越高耗时越长。团队运行中修改默认值不会影响正在执行的任务。审批策略在团队页按本次团队任务单独选择。
          </Text>
        </InfoBox>
      </Section>
    </View>
  );
}
