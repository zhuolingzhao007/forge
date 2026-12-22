import { Text, View } from "nsh";
import type { AppState } from "../../store";
import { ChoiceCard, Chip, Field, FormSelect } from "../../ui/primitives";
import type { SettingsDraft } from "./draft";
import { Divider, InfoBox, Section } from "./parts";

export function GeneralTab(props: { s: AppState; draft: SettingsDraft }) {
  const d = props.draft;
  const s = props.s;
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
        <Field label="命令沙箱层级">
          <FormSelect
            value={d.sandboxTier()}
            items={[
              { value: "workspace", title: "工作区（默认）：阻止提权和访问工作区外路径" },
              { value: "strict", title: "严格：只允许 .agent/project.toml 配置的命令" },
              { value: "off", title: "关闭：不额外限制命令" },
            ]}
            onChange={(v) => d.sandboxTier.set(v)}
            accessibilityLabel="命令沙箱层级"
            testID="settings-sandbox-tier"
          />
        </Field>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            沙箱层级作用于 run_command：工作区层级拒绝 sudo/doas 以及指向工作区外的绝对路径；严格层级还禁止网络工具并要求命令在 .agent/project.toml 的 [[commands]] 白名单内。
          </Text>
        </InfoBox>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            审批策略不再是全局设置：它属于每一次对话，可在对话框底部直接点击切换，历史对话会记住自己的策略。
          </Text>
        </InfoBox>
      </Section>
      <Divider />
      <Section
        title="MCP 服务器"
        icon="cpu"
        description="在项目根目录 .mcp.json 或 Forge 数据目录 mcp.json 的 mcpServers 中配置 stdio 服务器（command / args / env）。"
      >
        <If when={s.mcpError() !== ""}>
          <Text class="text-[12px] text-danger" style={{ lineHeight: 18 }}>{s.mcpError()}</Text>
        </If>
        <If when={s.mcpServers().length === 0 && s.mcpError() === ""}>
          <InfoBox>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              还没有配置 MCP 服务器。配置后模型可使用 mcp_list_tools / mcp_call / mcp_list_resources / mcp_read_resource 与外部工具和资源交互。
            </Text>
          </InfoBox>
        </If>
        <Each of={s.mcpServers()} key={(m) => m.name}>
          {(server) => (
            <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
              <Chip label="stdio" tone="accent" />
              <Text class="font-mono text-[12px] text-foreground truncate" style={{ maxWidth: 160 }}>
                {server().name}
              </Text>
              <Text class="font-mono text-[11px] text-faint flex-1 truncate">
                {[server().command, ...server().args].join(" ")}
              </Text>
            </View>
          )}
        </Each>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            示例：{"{\"mcpServers\":{\"fs\":{\"command\":\"npx\",\"args\":[\"-y\",\"@modelcontextprotocol/server-filesystem\",\".\"]}}}"}
          </Text>
        </InfoBox>
      </Section>
    </View>
  );
}
