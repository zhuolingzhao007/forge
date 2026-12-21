import { colorScheme, Scroll, signal, Text, token, View } from "nsh";
import type { InputRef } from "nsh";
import { Input, Popover } from "nsh/base";
import { titleBar } from "nsh/desktop";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { ModelInfo } from "../types";
import { modelValue } from "../lib/models";
import { THINKING_LEVELS } from "../lib/options";
import { modelLabel, thinkingLevelLabel } from "../ui/format";
import { Btn, IconBtn } from "../ui/primitives";
import { ProjectPopover } from "./ProjectPopover";

function ModelPopover(props: { state: AppState; open: () => boolean; setOpen: (v: boolean) => void }) {
  const s = props.state;
  const search = signal("");
  const searchRef = signal<InputRef>();
  const label = () => modelLabel(s.model(), s.models());
  const groups = () => {
    const q = search().trim().toLowerCase();
    const out: { provider: string; name: string; models: ModelInfo[] }[] = [];
    const providerOrder = s.providers().map((p) => p.id);
    const known: Record<string, string> = {};
    for (const p of s.providers()) known[p.id] = p.name;
    const ids: string[] = [];
    for (const p of providerOrder) if (!ids.includes(p)) ids.push(p);
    for (const m of s.models()) if (!ids.includes(m.provider)) ids.push(m.provider);
    for (const provider of ids) {
      const list = s.models().filter((m) => {
        if (m.provider !== provider) return false;
        if (!q) return true;
        return (
          m.id.toLowerCase().includes(q) ||
          m.name.toLowerCase().includes(q) ||
          m.provider.toLowerCase().includes(q) ||
          (known[m.provider] || "").toLowerCase().includes(q)
        );
      });
      if (list.length > 0) out.push({ provider, name: known[provider] || provider, models: list });
    }
    return out;
  };
  const pick = (value: string) => {
    s.setModel(value);
    props.setOpen(false);
    search.set("");
  };
  return (
    <Popover
      open={props.open()}
      onOpenChange={(e) => {
        props.setOpen(e.open);
        if (!e.open) search.set("");
      }}
      onOpen={() => {
        setTimeout(() => searchRef()?.focus(), 80);
      }}
      placement="bottom"
      align="start"
      offset={6}
      popupClass="bg-surface border border-border rounded-[10px] p-1.5 transition duration-150"
      popupStartingClass="opacity-0 -translate-y-1"
      popupEndingClass="opacity-0 -translate-y-1"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class="flex-row items-center gap-1.5 h-[30px] rounded-[8px] border border-border bg-surface px-2.5 transition duration-150 active:scale-[0.98] hover:border-border-strong hover:bg-surface-2"
          role="button"
          accessibilityLabel="选择模型"
          testID="model-trigger"
        >
          <Text class="text-[11px] text-muted-foreground uppercase tracking-[0.04em]">模型</Text>
          <Text class="text-[13px] text-foreground truncate" style={{ fontWeight: 550, maxWidth: 280 }}>
            {label()}
          </Text>
          <View class="text-muted-foreground">
            <Icon name="chevron-down" size={12} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 320 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          选择模型
        </Text>
        <If when={s.models().length > 10}>
          <View class="px-1 pb-1.5">
            <Input
              ref={searchRef}
              value={search()}
              onChange={(e) => search.set(e.value)}
              placeholder="搜索模型…"
              accessibilityLabel="搜索模型"
              testID="model-search"
              class="rounded-[7px] border border-border bg-surface-2 px-2 py-1.5 text-[12px] text-foreground placeholder:text-faint"
              style={{ height: 30 }}
            />
          </View>
        </If>
        <Btn variant="item" active={s.model() === "auto" || !s.model()} onPress={() => pick("auto")} testID="model-auto">
          <Text class="flex-1 text-[13px] text-foreground">Auto（首个可用）</Text>
          <Text class="text-[11px] text-muted-foreground">Pi</Text>
        </Btn>
        <Scroll style={{ maxHeight: 290 }} contentStyle={{ width: "100%" }}>
          <View class="flex-col">
            <Each of={groups()} key={(g) => g.provider}>
              {(group) => (
                <View class="flex-col">
                  <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
                    {group().provider}
                  </Text>
                  <Each of={group().models} key={(m) => modelValue(m)}>
                    {(m) => (
                      <Btn
                        variant="item"
                        active={s.model() === modelValue(m())}
                        onPress={() => pick(modelValue(m()))}
                      >
                        <Text class="flex-1 text-[13px] text-foreground truncate">{m().id}</Text>
                        <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 120 }}>
                          {m().name}
                        </Text>
                      </Btn>
                    )}
                  </Each>
                </View>
              )}
            </Each>
            <If when={groups().length === 0}>
              <Text class="text-[12px] text-muted-foreground px-2 py-3">没有匹配的模型</Text>
            </If>
          </View>
        </Scroll>
        <Text class="text-faint px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11 }}>
          在设置中可查看 Provider 与默认模型
        </Text>
      </View>
    </Popover>
  );
}

function ReasoningPopover(props: { state: AppState; open: () => boolean; setOpen: (v: boolean) => void }) {
  const s = props.state;
  const pick = (value: string) => {
    props.setOpen(false);
    void s.setThinkingLevel(value);
  };
  return (
    <Popover
      open={props.open()}
      onOpenChange={(e) => props.setOpen(e.open)}
      placement="bottom"
      align="start"
      offset={6}
      popupClass="bg-surface border border-border rounded-[10px] p-1.5 transition duration-150"
      popupStartingClass="opacity-0 -translate-y-1"
      popupEndingClass="opacity-0 -translate-y-1"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class="flex-row items-center gap-1.5 h-[30px] rounded-[8px] border border-border bg-surface px-2.5 transition duration-150 active:scale-[0.98] hover:border-border-strong hover:bg-surface-2"
          role="button"
          accessibilityLabel="选择思考程度"
          testID="thinking-trigger"
        >
          <View class="text-muted-foreground">
            <Icon name="sliders-horizontal" size={13} />
          </View>
          <Text class="text-[11px] text-muted-foreground uppercase tracking-[0.04em]">思考</Text>
          <Text class="text-[13px] text-foreground" style={{ fontWeight: 550 }}>
            {thinkingLevelLabel(s.settings().thinkingLevel)}
          </Text>
          <View class="text-muted-foreground">
            <Icon name="chevron-down" size={12} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 300 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          思考程度（全局）
        </Text>
        <Each of={THINKING_LEVELS} key={(o) => o.value}>
          {(option) => (
            <Btn
              variant="item"
              active={s.settings().thinkingLevel === option().value}
              onPress={() => pick(option().value)}
              testID={"thinking-option-" + option().value}
            >
              <Text class="flex-1 text-[12.5px] text-foreground">{option().title}</Text>
              <If when={s.settings().thinkingLevel === option().value}>
                <View class="text-accent">
                  <Icon name="check" size={13} />
                </View>
              </If>
            </Btn>
          )}
        </Each>
        <Text class="text-[10.5px] text-faint px-2 pt-1 pb-0.5" style={{ lineHeight: 15 }}>
          默认 中（medium）。模型不支持的档位由 Pi 自动调整；对所有新对话与团队任务生效。
        </Text>
      </View>
    </Popover>
  );
}

export function TopBar(props: { state: AppState }) {
  const s = props.state;
  const modelOpen = signal(false);
  const projectOpen = signal(false);
  const thinkingOpen = signal(false);
  const dotClass = () => {
    if (!s.backendOk()) return "bg-danger";
    if (s.anyBusy()) return "bg-primary animate-pulse";
    return "bg-success";
  };
  return (
    <View
      class="flex-row items-center gap-2 border-b border-border bg-surface"
      desktop={{ windowDrag: true }}
      style={{
        height: 52,
        flexShrink: 0,
        paddingLeft: Math.max(titleBar().left, 78) + 12,
        paddingRight: 12,
      }}
    >
      <View class="flex-1 flex-row items-center gap-2" style={{ height: "100%", minWidth: 0 }}>
        <View class="flex-row items-center gap-2 pr-1" style={{ flexShrink: 0 }}>
          <View
            class="items-center justify-center rounded-[8px]"
            style={{
              width: 26,
              height: 26,
              backgroundImage: `linear-gradient(135deg, ${token("primary")}, ${token("brand-end")})`,
              boxShadow: `0 2px 6px ${token("accent-weak")}`,
            }}
          >
            <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 700 }}>F</Text>
          </View>
          <Text class="text-[15px] text-foreground" style={{ fontWeight: 650, letterSpacing: -0.15 }}>Forge</Text>
        </View>

        <View class="bg-border" style={{ width: 1, height: 20, flexShrink: 0 }} />
        <ProjectPopover state={s} open={projectOpen} setOpen={projectOpen.set} />
        <ModelPopover state={s} open={modelOpen} setOpen={modelOpen.set} />
        <ReasoningPopover state={s} open={thinkingOpen} setOpen={thinkingOpen.set} />

        <View class="flex-1" />

        <If when={s.settings().contextMode}>
          <View
            class="flex-row items-center gap-1.5 h-[26px] rounded-full border border-primary bg-accent-weak px-2.5 text-accent transition duration-150 active:scale-[0.98]"
            role="button"
            accessibilityLabel="Context Mode 已开启，打开设置"
            testID="context-mode-indicator"
            onPress={() => s.settingsOpen.set(true)}
          >
            <Icon name="database" size={12} />
            <Text class="text-[11px]" style={{ fontWeight: 550 }}>Context Mode</Text>
          </View>
        </If>

        <View class="flex-row items-center gap-[7px] h-[28px] rounded-full border border-border bg-surface-2 px-2.5">
          <View
            class={dotClass() + " rounded-full"}
            style={{ width: 7, height: 7, boxShadow: `0 0 0 3px ${token("success-weak")}` }}
          />
          <Text class="text-[11.5px] text-muted-foreground whitespace-nowrap">
            {!s.backendOk() ? "后端未连接" : s.teamRunning() ? "团队执行中" : s.busy() ? "执行中" : "Runtime 就绪"}
          </Text>
        </View>

        <IconBtn
          name={colorScheme() === "dark" ? "sun" : "moon"}
          label="切换主题"
          onPress={() => s.toggleTheme()}
          testID="theme-toggle"
        />
        <IconBtn name="settings" label="设置" onPress={() => s.settingsOpen.set(true)} testID="settings-open" />
      </View>
    </View>
  );
}
