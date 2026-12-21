import { Text, View } from "nsh";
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
      <Section title="对话与执行" icon="message-square" description="全局生效：所有新对话与团队任务都会使用这里的设置。">
        <Field label="Context Mode">
          <View class="flex-row gap-2">
            <ChoiceCard
              active={!d.contextMode()}
              icon="database"
              title="关闭"
              description="标准上下文，完整返回工具输出"
              onPress={() => d.contextMode.set(false)}
              testID="settings-context-mode-off"
            />
            <ChoiceCard
              active={d.contextMode()}
              icon="database"
              title="开启"
              description="大输出写入本地索引，模型只看预览与搜索"
              onPress={() => d.contextMode.set(true)}
              testID="settings-context-mode-on"
            />
          </View>
        </Field>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            Context Mode 开启后，所有对话与团队任务都会暴露 ctx_* 工具：大文件整文件读取会被引导到本地索引，超长命令输出自动入库并返回预览。
          </Text>
        </InfoBox>
        <Field label="输入框快捷键提示">
          <FormSelect
            value={d.shortcutHints() ? "show" : "hide"}
            items={[
              { value: "hide", title: "隐藏（默认，给输入框留更多空间）" },
              { value: "show", title: "显示：Enter 发送 · Shift+Enter 换行" },
            ]}
            onChange={(v) => d.shortcutHints.set(v === "show")}
            accessibilityLabel="输入框快捷键提示"
            testID="settings-shortcut-hints"
          />
        </Field>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            审批策略不再是全局设置：它属于每一次对话，可在对话框底部直接点击切换，历史对话会记住自己的策略。
          </Text>
        </InfoBox>
      </Section>
    </View>
  );
}
