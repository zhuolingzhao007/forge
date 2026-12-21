import { colorScheme, Scroll, signal, Text, token, View } from "nsh";
import type { InputRef } from "nsh";
import { Input, Popover } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { ModelInfo, Project } from "../types";
import { modelValue } from "../lib/models";
import { modelLabel, shortPath } from "../ui/format";
import { Btn, IconBtn } from "../ui/primitives";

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
          <Text class="text-[13px] text-foreground truncate" style={{ fontWeight: 550, maxWidth: 200 }}>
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

function ProjectPopover(props: { state: AppState; open: () => boolean; setOpen: (v: boolean) => void }) {
  const s = props.state;
  const pick = (p: Project) => {
    s.selectProject(p);
    props.setOpen(false);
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
          accessibilityLabel="切换项目"
          testID="project-trigger"
        >
          <View class="text-muted-foreground">
            <Icon name="folder" size={14} />
          </View>
          <Text class="text-[13px] text-foreground truncate" style={{ fontWeight: 550, maxWidth: 200 }}>
            {s.project() ? s.project()!.name : "选择项目"}
          </Text>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 300 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          已打开的项目
        </Text>
        <Each of={s.projects()} key={(p) => p.id}>
          {(p) => (
            <Btn
              variant="item"
              active={s.project()?.id === p().id}
              onPress={() => pick(p())}
            >
              <Text class="text-[13px] text-foreground flex-1 truncate">{p().name}</Text>
              <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 160 }}>
                {shortPath(p().root)}
              </Text>
            </Btn>
          )}
        </Each>
        <If when={s.projects().length === 0}>
          <Text class="text-[12px] text-muted-foreground px-2 py-2">还没有打开过的项目</Text>
        </If>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          打开其他项目
        </Text>
        <Btn variant="item" onPress={() => { props.setOpen(false); void s.openProject(); }} testID="open-folder">
          <Icon name="folder" size={14} />
          <Text class="flex-1 text-[13px] text-foreground">选择文件夹…</Text>
        </Btn>
      </View>
    </Popover>
  );
}

export function TopBar(props: { state: AppState }) {
  const s = props.state;
  const modelOpen = signal(false);
  const projectOpen = signal(false);
  const dotClass = () => {
    if (!s.backendOk()) return "bg-danger";
    if (s.anyBusy()) return "bg-primary animate-pulse";
    return "bg-success";
  };
  return (
    <View
      class="flex-row items-center gap-[10px] border-b border-border bg-surface px-3"
      style={{ height: 48, flexShrink: 0 }}
    >
      <View class="flex-row items-center gap-2 pr-2">
        <View
          class="items-center justify-center rounded-[7px]"
          style={{
            width: 24,
            height: 24,
            backgroundImage: `linear-gradient(135deg, ${token("primary")}, ${token("brand-end")})`,
          }}
        >
          <Text class="text-[13px] text-primary-foreground" style={{ fontWeight: 700 }}>F</Text>
        </View>
        <Text class="text-[15px] text-foreground" style={{ fontWeight: 650, letterSpacing: -0.15 }}>Forge</Text>
      </View>

      <ProjectPopover state={s} open={projectOpen} setOpen={projectOpen.set} />
      <ModelPopover state={s} open={modelOpen} setOpen={modelOpen.set} />
      <View
        class={
          "flex-row items-center gap-1.5 h-[30px] rounded-[8px] border px-2.5 transition duration-150 active:scale-[0.98] " +
          (s.settings().contextMode
            ? "border-primary bg-accent-weak text-accent"
            : "border-border bg-surface text-muted-foreground hover:border-border-strong hover:bg-surface-2")
        }
        role="button"
        accessibilityLabel="切换 Context Mode：大输出转存本地索引，减少上下文占用"
        testID="context-mode-toggle"
        onPress={() => void s.setContextMode(!s.settings().contextMode)}
      >
        <Icon name="database" size={13} />
        <Text class="text-[12px]" style={{ fontWeight: 550 }}>Context Mode</Text>
      </View>

      <View class="flex-1" />

      <View class="flex-row items-center gap-[7px] px-1.5">
        <View
          class={dotClass() + " rounded-full"}
          style={{ width: 7, height: 7, boxShadow: `0 0 0 3px ${token("success-weak")}` }}
        />
        <Text class="text-[12px] text-muted-foreground">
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
  );
}
