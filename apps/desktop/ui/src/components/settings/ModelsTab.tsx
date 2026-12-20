import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { modelValue } from "../../lib/models";
import type { AppState } from "../../store";
import { Btn, Chip, Field, FormSelect } from "../../ui/primitives";
import type { SettingsDraft } from "./draft";
import { Divider, InfoBox, Section } from "./parts";

export function ModelsTab(props: { s: AppState; draft: SettingsDraft }) {
  const s = props.s;
  const d = props.draft;

  const providerItems = () => {
    const list = s.providers();
    if (list.length > 0) {
      return list.map((p) => {
        const detail = p.baseUrl ? p.baseUrl : p.name && p.name !== p.id ? p.name : "";
        return { value: p.id, title: detail ? `${p.id}（${detail}）` : p.id };
      });
    }
    const ids: string[] = [];
    for (const m of s.models()) if (!ids.includes(m.provider)) ids.push(m.provider);
    return ids.map((id) => ({ value: id, title: id }));
  };

  const modelItems = () => {
    const prov = d.provider();
    const filtered = s.models().filter((m) => !prov || m.provider === prov);
    return [
      { value: "auto", title: "Auto（首个可用）" },
      ...filtered.map((m) => ({ value: modelValue(m), title: `${m.provider}/${m.id}` })),
    ];
  };

  const changeProvider = (value: string) => {
    d.provider.set(value);
    const cur = d.defaultModel();
    if (cur !== "auto" && !cur.startsWith(value + "::")) {
      const first = s.models().find((m) => m.provider === value);
      d.defaultModel.set(first ? modelValue(first) : "auto");
    }
  };

  const providerInfo = () => s.providers().find((p) => p.id === d.provider());
  const authHint = () => {
    const info = providerInfo();
    if (!info) return "沿用 Pi 配置与系统凭据（~/.pi/agent/auth.json）";
    if (info.configured) return `已检测到 ${info.id} 的凭据 · 沿用 Pi 配置`;
    return "未检测到该 Provider 凭据 · 留空则沿用 Pi 配置";
  };

  const refresh = async () => {
    if (d.refreshing()) return;
    d.refreshing.set(true);
    d.modelHint.set("");
    await s.refreshModels();
    d.refreshing.set(false);
    d.modelHint.set(`已重新读取 ${s.models().length} 个模型`);
  };

  return (
    <View class="flex-col gap-4">
      <Section title="模型供应商 Provider">
        <Field label="当前供应商">
          <FormSelect
            value={d.provider()}
            items={providerItems()}
            onChange={changeProvider}
            accessibilityLabel="模型供应商 Provider"
            testID="settings-provider"
          />
        </Field>
        <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
          <View class="flex-row items-center gap-1.5">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
              {providerInfo()?.name || d.provider() || "未选择"}
            </Text>
            <Chip
              label={providerInfo()?.configured ? "已检测到凭据" : "未检测到凭据"}
              tone={providerInfo()?.configured ? "success" : "default"}
            />
            <View class="flex-1" />
            <Chip label={`${providerInfo()?.modelCount ?? 0} 个模型`} />
          </View>
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[11.5px] text-muted-foreground">Base URL</Text>
            <Text class="font-mono text-[11.5px] text-foreground flex-1 text-right truncate">
              {providerInfo()?.baseUrl || "使用 Pi 默认地址"}
            </Text>
          </View>
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[11.5px] text-muted-foreground">凭据来源</Text>
            <Text class="font-mono text-[11.5px] text-muted-foreground flex-1 text-right truncate">
              {(s.piDir() || "~/.pi/agent") + "/auth.json"}
            </Text>
          </View>
        </View>
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn variant="pill" disabled={d.refreshing()} onPress={() => void refresh()} testID="settings-refresh-models">
            <If when={d.refreshing()} else={<Icon name="refresh-cw" size={12} />}>
              <View class="animate-spin">
                <Icon name="loader-circle" size={12} />
              </View>
            </If>
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
              {d.refreshing() ? "读取中…" : "重新读取模型列表"}
            </Text>
          </Btn>
          <Text class="text-[11px] text-faint flex-1" style={{ lineHeight: 17 }}>
            凭据由 Pi 统一管理，Forge 只展示状态，不写入密钥。
          </Text>
        </View>
        <If when={d.modelHint() !== ""}>
          <Text class="text-[11.5px] text-muted-foreground">{d.modelHint()}</Text>
        </If>
      </Section>
      <Divider />
      <Section title="默认模型" description="新对话和新团队任务会默认使用这个模型；也可以在顶部模型选择器临时切换。">
        <Field label="模型">
          <FormSelect
            value={d.defaultModel()}
            items={modelItems()}
            onChange={(v) => d.defaultModel.set(v)}
            accessibilityLabel="默认模型"
            testID="settings-default-model"
          />
        </Field>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>{authHint()}</Text>
        </InfoBox>
      </Section>
    </View>
  );
}
