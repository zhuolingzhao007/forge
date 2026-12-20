import { effect, Scroll, signal, Text, View } from "nsh";
import { Dialog } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { Btn, Field, FormSelect, IconBtn } from "../ui/primitives";

export function SettingsDialog(props: { state: AppState }) {
  const s = props.state;
  const provider = signal("");
  const defaultModel = signal("auto");
  const approval = signal("allow");

  effect(() => {
    if (!s.settingsOpen()) return;
    const mv = s.model();
    const sep = mv.indexOf("::");
    const currentProvider = sep > 0 ? mv.slice(0, sep) : "";
    const provs = s.providers();
    const fallback = provs.length > 0 ? provs[0].id : "";
    if (currentProvider && (provs.length === 0 || provs.some((p) => p.id === currentProvider))) {
      provider.set(currentProvider);
    } else {
      provider.set(fallback);
    }
    defaultModel.set(mv || "auto");
    approval.set(s.settings().approvalPolicy || "allow");
  });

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
    const prov = provider();
    const filtered = s.models().filter((m) => !prov || m.provider === prov);
    return [
      { value: "auto", title: "Auto（首个可用）" },
      ...filtered.map((m) => ({ value: m.provider + "::" + m.id, title: `${m.provider}/${m.id}` })),
    ];
  };

  const changeProvider = (value: string) => {
    provider.set(value);
    const cur = defaultModel();
    if (cur !== "auto" && !cur.startsWith(value + "::")) {
      const first = s.models().find((m) => m.provider === value);
      defaultModel.set(first ? first.provider + "::" + first.id : "auto");
    }
  };

  const authHint = () => {
    const info = s.providers().find((p) => p.id === provider());
    if (!info) return "沿用 Pi 配置与系统凭据（~/.pi/agent/auth.json）";
    if (info.configured) return `已检测到 ${info.id} 的凭据 · 沿用 Pi 配置`;
    return "未检测到该 Provider 凭据 · 留空则沿用 Pi 配置";
  };

  const save = () => {
    void s.saveSettings({ model: defaultModel(), approvalPolicy: approval() });
    s.settingsOpen.set(false);
  };

  const inputClass = "rounded-[8px] border border-border-strong bg-surface px-2.5 text-[13px] text-foreground placeholder:text-faint focus:border-primary";

  return (
    <Dialog
      open={s.settingsOpen()}
      animation="fade"
      role="dialog"
      accessibilityLabel="设置"
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) s.settingsOpen.set(false);
      }}
      onCancel={() => s.settingsOpen.set(false)}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => s.settingsOpen.set(false)}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{
            width: 560,
            maxWidth: "92%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center justify-between border-b border-border px-4 py-3.5">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>设置</Text>
            <IconBtn name="x" label="关闭" size={15} onPress={() => s.settingsOpen.set(false)} />
          </View>

          <Scroll style={{ maxHeight: 480 }}>
            <View class="flex-col gap-3.5 px-4 py-3.5">
              <Field label="模型供应商 Provider">
                <FormSelect
                  value={provider()}
                  items={providerItems()}
                  onChange={changeProvider}
                  accessibilityLabel="模型供应商 Provider"
                  testID="settings-provider"
                />
              </Field>

              <Field label="API Key / Base URL">
                <View class={inputClass + " flex-row items-center"} style={{ height: 36 }}>
                  <Text class="text-[13px] text-muted-foreground truncate">{authHint()}</Text>
                </View>
              </Field>

              <Field label="默认模型">
                <FormSelect
                  value={defaultModel()}
                  items={modelItems()}
                  onChange={(v) => defaultModel.set(v)}
                  accessibilityLabel="默认模型"
                  testID="settings-default-model"
                />
              </Field>

              <Field label="数据目录">
                <View class={inputClass + " flex-row items-center"} style={{ height: 36 }}>
                  <Text class="text-[13px] text-foreground truncate" testID="settings-data-dir">{s.dataDir()}</Text>
                </View>
              </Field>

              <Field label="审批策略">
                <FormSelect
                  value={approval()}
                  items={[
                    { value: "allow", title: "项目内写入自动允许（当前）" },
                    { value: "ask", title: "每次写入前询问" },
                    { value: "readonly", title: "只读模式" },
                  ]}
                  onChange={(v) => approval.set(v)}
                  accessibilityLabel="审批策略"
                  testID="settings-approval"
                />
              </Field>

              <View class="flex-row items-start gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
                <View class="text-muted-foreground" style={{ marginTop: 1 }}>
                  <Icon name="shield-check" size={13} />
                </View>
                <Text class="flex-1 text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                  模型选择会记住并用于下一次运行；"每次写入前询问"会在对话中显示审批卡片，"只读模式"禁止 Agent 写入与执行命令。
                </Text>
              </View>
            </View>
          </Scroll>

          <View class="flex-row justify-end gap-2 border-t border-border px-4 py-3">
            <Btn onPress={() => s.settingsOpen.set(false)} testID="settings-cancel">
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>取消</Text>
            </Btn>
            <Btn variant="primary" onPress={save} testID="settings-save">
              <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 550 }}>保存</Text>
            </Btn>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
