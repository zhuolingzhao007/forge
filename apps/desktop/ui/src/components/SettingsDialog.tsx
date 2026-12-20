import { colorScheme, effect, Scroll, signal, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Dialog } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { Btn, ChoiceCard, Chip, Field, FormSelect, IconBtn } from "../ui/primitives";

type SettingsTab = "general" | "models" | "team" | "data";

const TABS: { id: SettingsTab; label: string; icon: string }[] = [
  { id: "general", label: "通用", icon: "sliders-horizontal" },
  { id: "models", label: "模型与供应商", icon: "cpu" },
  { id: "team", label: "团队默认", icon: "git-branch" },
  { id: "data", label: "数据与关于", icon: "database" },
];

const VERIFY_ITEMS = [
  { value: "none", title: "不自动验证" },
  { value: "L1", title: "L1 · 类型与 lint" },
  { value: "L2", title: "L2 · 定向测试" },
  { value: "L3", title: "L3 · 全量测试" },
  { value: "L4", title: "L4 · 集成测试" },
  { value: "L5", title: "L5 · 完整验证" },
];

const AGENT_ITEMS = [
  { value: "1", title: "1 个 Agent" },
  { value: "2", title: "2 个 Agent" },
  { value: "3", title: "3 个 Agent" },
  { value: "4", title: "4 个 Agent" },
  { value: "6", title: "6 个 Agent" },
  { value: "8", title: "8 个 Agent" },
];

function Section(props: { title: string; icon?: string; description?: string; children?: JSX.Element }) {
  return (
    <View class="flex-col gap-2.5">
      <View class="flex-row items-center gap-2">
        <If when={!!props.icon && props.icon !== ""}>
          <View class="text-muted-foreground">
            <Icon name={props.icon || ""} size={14} />
          </View>
        </If>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{props.title}</Text>
      </View>
      <If when={!!props.description && props.description !== ""}>
        <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18, marginTop: -4 }}>{props.description || ""}</Text>
      </If>
      {props.children}
    </View>
  );
}

function InfoBox(props: { children?: JSX.Element }) {
  return (
    <View class="flex-row items-start gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
      <View class="text-muted-foreground" style={{ marginTop: 1 }}>
        <Icon name="shield-check" size={13} />
      </View>
      <View class="flex-1">{props.children}</View>
    </View>
  );
}

function PathRow(props: { label: string; path: () => string; onOpen?: () => void; openTestID?: string; editable?: boolean }) {
  return (
    <View class="flex-col gap-[5px]">
      <Text class="text-[12px] text-muted-foreground" style={{ fontWeight: 550 }}>{props.label}</Text>
      <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
        <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{props.path() || "—"}</Text>
        <If when={!!props.onOpen}>
          <Btn variant="pill" onPress={() => props.onOpen && props.onOpen()} testID={props.openTestID}>
            <Icon name="folder-open" size={12} />
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>在访达中打开</Text>
          </Btn>
        </If>
      </View>
    </View>
  );
}

function ShortcutRow(props: { label: string; keys: string[][] }) {
  return (
    <View class="flex-row items-center justify-between">
      <Text class="text-[12px] text-muted-foreground">{props.label}</Text>
      <View class="flex-row items-center gap-1">
        <Each of={props.keys} key="index">
          {(combo, i) => (
            <View class="flex-row items-center gap-1">
              <If when={i() > 0}>
                <Text class="text-[11px] text-faint">+</Text>
              </If>
              <Each of={combo()} key="index">
                {(key) => (
                  <View class="rounded-[5px] border border-border-strong bg-surface px-1.5 py-[1px]">
                    <Text class="font-mono text-[11px] text-foreground">{key()}</Text>
                  </View>
                )}
              </Each>
            </View>
          )}
        </Each>
      </View>
    </View>
  );
}

export function SettingsDialog(props: { state: AppState }) {
  const s = props.state;
  const tab = signal<SettingsTab>("general");
  const provider = signal("");
  const defaultModel = signal("auto");
  const approval = signal("allow");
  const theme = signal("light");
  const teamAgents = signal("2");
  const teamVerify = signal("none");
  const openErr = signal("");
  const refreshing = signal(false);
  const modelHint = signal("");

  let wasOpen = false;
  effect(() => {
    if (!s.settingsOpen()) {
      wasOpen = false;
      return;
    }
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
    const savedTheme = s.settings().theme;
    theme.set(savedTheme === "dark" || (savedTheme !== "light" && colorScheme() === "dark") ? "dark" : "light");
    teamAgents.set(s.teamMaxAgents());
    teamVerify.set(s.teamVerifyLevel());
    if (!wasOpen) {
      wasOpen = true;
      tab.set("general");
      openErr.set("");
      modelHint.set("");
    }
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

  const providerInfo = () => s.providers().find((p) => p.id === provider());
  const authHint = () => {
    const info = providerInfo();
    if (!info) return "沿用 Pi 配置与系统凭据（~/.pi/agent/auth.json）";
    if (info.configured) return `已检测到 ${info.id} 的凭据 · 沿用 Pi 配置`;
    return "未检测到该 Provider 凭据 · 留空则沿用 Pi 配置";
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

  const save = () => {
    void s.saveSettings({
      model: defaultModel(),
      approvalPolicy: approval(),
      theme: theme(),
      teamMaxAgents: Number(teamAgents()) || 2,
      teamVerifyLevel: teamVerify(),
    });
    s.settingsOpen.set(false);
  };

  const openFolder = async (path: string) => {
    openErr.set("");
    const err = await s.openPath(path);
    if (err) openErr.set("打开目录失败: " + err);
  };

  const refresh = async () => {
    if (refreshing()) return;
    refreshing.set(true);
    modelHint.set("");
    await s.refreshModels();
    refreshing.set(false);
    modelHint.set(`已重新读取 ${s.models().length} 个模型`);
  };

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
            width: 760,
            maxWidth: "94%",
            height: 560,
            maxHeight: "86%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center justify-between border-b border-border px-4 py-3.5" style={{ flexShrink: 0 }}>
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>设置</Text>
            <IconBtn name="x" label="关闭" size={15} onPress={() => s.settingsOpen.set(false)} testID="settings-close" />
          </View>

          <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
            <View class="flex-col gap-0.5 border-r border-border bg-surface-2 p-2" style={{ width: 172, flexShrink: 0 }}>
              <Each of={TABS} key={(t) => t.id}>
                {(t) => (
                  <Btn
                    variant="nav"
                    active={tab() === t().id}
                    onPress={() => tab.set(t().id)}
                    class="w-full justify-start"
                    testID={"settings-tab-" + t().id}
                  >
                    <Icon name={t().icon} size={15} />
                    <Text class="text-[12.5px]" style={{ fontWeight: tab() === t().id ? 550 : 400 }}>{t().label}</Text>
                  </Btn>
                )}
              </Each>
              <View class="flex-1" />
              <View class="px-2 pb-1">
                <Text class="text-[10.5px] text-faint" style={{ lineHeight: 15 }}>{"设置保存在\n"}{s.dataDir() ? s.dataDir() + "/ui-settings.json" : "~/.forge/ui-settings.json"}</Text>
              </View>
            </View>

            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col gap-4 px-4 py-4">
                <If when={tab() === "general"}>
                  <Section title="外观" icon="sun" description="保存后立即生效，并记住到下一次启动。">
                    <View class="flex-row gap-2">
                      <ChoiceCard
                        active={theme() === "light"}
                        icon="sun"
                        title="浅色"
                        description="明亮清晰"
                        onPress={() => theme.set("light")}
                        testID="settings-theme-light"
                      />
                      <ChoiceCard
                        active={theme() === "dark"}
                        icon="moon"
                        title="深色"
                        description="适合长时间专注"
                        onPress={() => theme.set("dark")}
                        testID="settings-theme-dark"
                      />
                    </View>
                  </Section>
                  <View class="bg-border" style={{ height: 1 }} />
                  <Section title="审批策略" icon="shield-check">
                    <Field label="Agent 写入文件 / 执行命令前">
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
                    <InfoBox>
                      <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                        「每次写入前询问」会在对话或团队任务里显示审批卡片；「只读模式」禁止 Agent 写入文件与执行命令。会话与团队共用同一策略。
                      </Text>
                    </InfoBox>
                  </Section>
                </If>

                <If when={tab() === "models"}>
                  <Section title="模型供应商 Provider">
                    <Field label="当前供应商">
                      <FormSelect
                        value={provider()}
                        items={providerItems()}
                        onChange={changeProvider}
                        accessibilityLabel="模型供应商 Provider"
                        testID="settings-provider"
                      />
                    </Field>
                    <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
                      <View class="flex-row items-center gap-1.5">
                        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
                          {providerInfo()?.name || provider() || "未选择"}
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
                      <Btn variant="pill" disabled={refreshing()} onPress={() => void refresh()} testID="settings-refresh-models">
                        <If when={refreshing()} else={<Icon name="refresh-cw" size={12} />}>
                          <View class="animate-spin">
                            <Icon name="loader-circle" size={12} />
                          </View>
                        </If>
                        <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
                          {refreshing() ? "读取中…" : "重新读取模型列表"}
                        </Text>
                      </Btn>
                      <Text class="text-[11px] text-faint flex-1" style={{ lineHeight: 17 }}>
                        凭据由 Pi 统一管理，Forge 只展示状态，不写入密钥。
                      </Text>
                    </View>
                    <If when={modelHint() !== ""}>
                      <Text class="text-[11.5px] text-muted-foreground">{modelHint()}</Text>
                    </If>
                  </Section>
                  <View class="bg-border" style={{ height: 1 }} />
                  <Section title="默认模型" description="新对话和新团队任务会默认使用这个模型；也可以在顶部模型选择器临时切换。">
                    <Field label="模型">
                      <FormSelect
                        value={defaultModel()}
                        items={modelItems()}
                        onChange={(v) => defaultModel.set(v)}
                        accessibilityLabel="默认模型"
                        testID="settings-default-model"
                      />
                    </Field>
                    <InfoBox>
                      <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>{authHint()}</Text>
                    </InfoBox>
                  </Section>
                </If>

                <If when={tab() === "team"}>
                  <Section title="团队执行默认值" icon="git-branch" description="新生成的团队计划会默认带上这些参数；每次启动前仍可在团队页临时修改。">
                    <Field label="默认并行 Agent 上限">
                      <FormSelect
                        value={teamAgents()}
                        items={AGENT_ITEMS}
                        onChange={(v) => teamAgents.set(v)}
                        accessibilityLabel="默认并行 Agent 上限"
                        testID="settings-team-agents"
                      />
                    </Field>
                    <Field label="全部任务完成后自动验证">
                      <FormSelect
                        value={teamVerify()}
                        items={VERIFY_ITEMS}
                        onChange={(v) => teamVerify.set(v)}
                        accessibilityLabel="全部任务完成后自动验证"
                        testID="settings-team-verify"
                      />
                    </Field>
                  </Section>
                  <View class="bg-border" style={{ height: 1 }} />
                  <Section title="当前上下文">
                    <View class="flex-row items-center gap-1.5 flex-wrap">
                      <Chip label={`模型 ${modelDisplay()}`} tone="accent" />
                      <Chip label={approvalLabel()} />
                    </View>
                    <InfoBox>
                      <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                        相同写入范围的任务会自动串行；验证等级越高耗时越长。团队运行中修改默认值不会影响正在执行的任务。
                      </Text>
                    </InfoBox>
                  </Section>
                </If>

                <If when={tab() === "data"}>
                  <Section title="存储位置" icon="database">
                    <PathRow
                      label="数据目录（数据库、会话、附件）"
                      path={() => s.dataDir()}
                      onOpen={() => void openFolder(s.dataDir())}
                      openTestID="settings-open-data"
                    />
                    <PathRow
                      label="当前项目"
                      path={() => (s.project() ? s.project()!.root : "")}
                      onOpen={s.project() ? () => void openFolder(s.project()!.root) : undefined}
                      openTestID="settings-open-project"
                    />
                    <PathRow label="Pi 配置目录（模型与凭据）" path={() => s.piDir()} />
                    <If when={openErr() !== ""}>
                      <Text class="text-[11.5px] text-danger">{openErr()}</Text>
                    </If>
                  </Section>
                  <View class="bg-border" style={{ height: 1 }} />
                  <Section title="关于">
                    <View class="flex-row gap-2">
                      <View class="flex-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
                        <Text class="text-[11px] text-muted-foreground">桌面端版本</Text>
                        <Text class="text-[12.5px] text-foreground pt-0.5" style={{ fontWeight: 550 }}>
                          Forge Desktop {s.appVersion() || "0.1.0"}
                        </Text>
                      </View>
                      <View class="flex-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
                        <Text class="text-[11px] text-muted-foreground">运行时</Text>
                        <Text class="text-[12.5px] text-foreground pt-0.5" style={{ fontWeight: 550 }}>
                          Pi Node 子进程 · {s.models().length} 个模型
                        </Text>
                      </View>
                    </View>
                  </Section>
                  <View class="bg-border" style={{ height: 1 }} />
                  <Section title="快捷键">
                    <View class="flex-col gap-1.5">
                      <ShortcutRow label="发送消息" keys={[["Enter"]]} />
                      <ShortcutRow label="换行" keys={[["Shift", "Enter"]]} />
                      <ShortcutRow label="关闭弹窗" keys={[["Esc"]]} />
                    </View>
                  </Section>
                </If>
              </View>
            </Scroll>
          </View>

          <View class="flex-row items-center justify-between gap-2 border-t border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <Text class="text-[11px] text-faint">修改不会自动保存</Text>
            <View class="flex-row items-center gap-2">
              <Btn onPress={() => s.settingsOpen.set(false)} testID="settings-cancel">
                <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>取消</Text>
              </Btn>
              <Btn variant="primary" onPress={save} testID="settings-save">
                <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 550 }}>保存</Text>
              </Btn>
            </View>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
