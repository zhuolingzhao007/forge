import { effect, Scroll, signal, Text, View } from "nsh";
import type { InputRef } from "nsh";
import { NativeInput as Input } from "../ui/input";
import { Popover } from "../ui/overlays";
import { Icon } from "ui-native";
import { modelValue } from "../lib/models";
import type { AppState } from "../store";
import type { ModelInfo } from "../types";
import { modelLabel } from "../ui/format";
import { Btn } from "../ui/primitives";
import { CONTROL_MOTION_CLASS } from "../ui/motion";
import { t } from "../i18n";

/** Per-conversation model picker shown inside the composer. */
export function ModelPopover(props: {
  state: AppState;
  value: () => string;
  onChange: (value: string) => void;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const s = props.state;
  const search = signal("");
  const searchRef = signal<InputRef>();
  const label = () => modelLabel(props.value(), s.models());
  const compactLabel = () => {
    const v = props.value();
    if (!v || v === "auto") return "Auto";
    const found = s.models().find((m) => modelValue(m) === v);
    const id = found ? found.id : v.includes("::") ? v.slice(v.indexOf("::") + 2) : v;
    const parts = id.split("/");
    return parts[parts.length - 1] || id;
  };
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
    if (props.disabled) return;
    props.onChange(value);
    props.setOpen(false);
    search.set("");
  };
  effect(() => {
    if (!props.disabled || !props.open()) return;
    const timer = setTimeout(() => {
      if (props.disabled && props.open()) props.setOpen(false);
    }, 0);
    return () => clearTimeout(timer);
  });
  return (
    <Popover
      open={props.open()}
      onOpenChange={(e) => {
        if (props.disabled && e.open) return;
        props.setOpen(e.open);
        if (!e.open) search.set("");
      }}
      onOpen={() => {
        setTimeout(() => searchRef()?.focus(), 80);
      }}
      placement="top"
      align="start"
      offset={6}
      popupClass="bg-surface border border-border rounded-[10px] p-1.5"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class={
            "flex-row items-center gap-1 h-[28px] rounded-[8px] px-[5px] " + (props.disabled ? "" : CONTROL_MOTION_CLASS + " ") +
            (props.disabled
              ? "opacity-55"
              : "hover:bg-surface hover:shadow-[0_1px_2px_rgba(16,24,40,0.06)]")
          }
          role="button"
          accessibilityLabel={t("chat.selectModelLabel", { label: label() })}
          testID="composer-model-trigger"
          style={{ flexShrink: 1, minWidth: 0, overflow: "hidden" }}
        >
          <View class="text-faint shrink-0">
            <Icon name="cpu" size={12} />
          </View>
          <Text class="text-[11.5px] text-foreground truncate" style={{ fontWeight: 600, maxWidth: 140, minWidth: 0, flexShrink: 1, overflow: "hidden" }}>
            {compactLabel()}
          </Text>
          <View class="text-faint shrink-0">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 320 }}>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          {t("chat.currentModel")}
        </Text>
        <If when={s.models().length > 10}>
          <View class="px-1 pb-1.5">
            <Input
              ref={searchRef}
              value={search()}
              onChange={(e) => search.set(e.value)}
              placeholder={t("settings.searchModels")}
              accessibilityLabel={t("settings.models.searchModels")}
              testID="model-search"
              class="rounded-[7px] border border-border bg-surface-2 px-2 py-1.5 text-[12px] text-foreground placeholder:text-faint"
              style={{ height: 30 }}
            />
          </View>
        </If>
        <Btn variant="item" active={props.value() === "auto" || !props.value()} onPress={() => pick("auto")} testID="model-auto">
          <Text class="flex-1 text-[13px] text-foreground">{t("settings.autoFirstAvailable")}</Text>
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
                        active={props.value() === modelValue(m())}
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
              <Text class="text-[12px] text-muted-foreground px-2 py-3">{t("settings.models.noMatchingModels")}</Text>
            </If>
          </View>
        </Scroll>
        <Text class="text-[10.5px] text-faint px-2 pt-1.5 pb-0.5" style={{ lineHeight: 15 }}>
          {t("chat.modelScopeNote")}
        </Text>
      </View>
    </Popover>
  );
}
