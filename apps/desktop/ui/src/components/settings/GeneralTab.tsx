import { Text, View } from "nsh";
import { APPROVAL_POLICY_OPTIONS } from "../../lib/options";
import { ChoiceCard, Field, FormSelect } from "../../ui/primitives";
import type { SettingsDraft } from "./draft";
import { Divider, InfoBox, Section } from "./parts";

export function GeneralTab(props: { draft: SettingsDraft }) {
  const d = props.draft;
  return (
    <View class="flex-col gap-4">
      <Section title="外观" icon="sun" description="保存后立即生效，并记住到下一次启动。">
        <View class="flex-row gap-2">
          <ChoiceCard
            active={d.theme() === "light"}
            icon="sun"
            title="浅色"
            description="明亮清晰"
            onPress={() => d.theme.set("light")}
            testID="settings-theme-light"
          />
          <ChoiceCard
            active={d.theme() === "dark"}
            icon="moon"
            title="深色"
            description="适合长时间专注"
            onPress={() => d.theme.set("dark")}
            testID="settings-theme-dark"
          />
        </View>
      </Section>
      <Divider />
      <Section title="审批策略" icon="shield-check">
        <Field label="Agent 写入文件 / 执行命令前">
          <FormSelect
            value={d.approval()}
            items={APPROVAL_POLICY_OPTIONS}
            onChange={(v) => d.approval.set(v)}
            accessibilityLabel="审批策略"
            testID="settings-approval"
          />
        </Field>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            「每次写入前询问」会在对话或团队任务里显示审批卡片；「只读模式」禁止 Agent 写入文件与执行命令。会话与团队共用同一策略。
          </Text>
        </InfoBox>
      </Section>
    </View>
  );
}
