import { effect, signal, Text, View } from "nsh";
import type { InputRef } from "nsh";
import { NativeInput as Input } from "../ui/input";
import { Icon } from "ui-native";
import { modelValue } from "../lib/models";
import type { AppState } from "../store";
import type { ModelInfo } from "../types";
import { modelLabel } from "../ui/format";
import { ChoicePopover, OptionRow } from "../ui/choice";
import { COLOR_MOTION_CLASS } from "../ui/motion";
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
    <ChoicePopover
      open={props.open()}
      onOpenChange={(open) => {
        if (props.disabled && open) return;
        props.setOpen(open);
        if (!open) search.set("");
      }}
      onOpen={() => {
        setTimeout(() => searchRef()?.focus(), 80);
      }}
      placement="top"
      align="start"
      width={320}
      listMaxHeight={256}
      title={t("chat.currentModel")}
      headerExtra={
        <View class="flex-col gap-1.5">
          <If when={s.models().length > 10}>
            <Input
              ref={searchRef}
              value={search()}
              onChange={(e) => search.set(e.value)}
              placeholder={t("settings.searchModels")}
              accessibilityLabel={t("settings.models.searchModels")}
              testID="model-search"
              class="bg-surface-2 text-xs"
            />
          </If>
          <OptionRow
            title={t("settings.autoFirstAvailable")}
            meta="Pi"
            selected={props.value() === "auto" || !props.value()}
            testID="model-auto"
            onPress={() => pick("auto")}
          />
        </View>
      }
      footerNote={t("chat.modelScopeNote")}
      trigger={
        <View
          class={"flex-row items-center gap-1.5 rounded-lg px-2 h-7 " + (props.disabled ? "opacity-50" : "hover:bg-surface " + COLOR_MOTION_CLASS)}
          role="button"
          accessibilityLabel={t("chat.selectModelLabel", { label: label() })}
          testID="composer-model-trigger"
          style={{ flexShrink: 1, minWidth: 0, overflow: "hidden" }}
        >
          <View class="text-faint shrink-0"><Icon name="cpu" size={12} /></View>
          <Text class="text-xs text-foreground font-medium truncate" style={{ maxWidth: 140, minWidth: 0, flexShrink: 1, overflow: "hidden" }}>
            {compactLabel()}
          </Text>
          <View class="text-faint shrink-0"><Icon name="chevron-down" size={11} /></View>
        </View>
      }
    >
      <Each of={groups()} key={(g) => g.provider}>
        {(group) => (
          <View class="w-full flex-col">
            <Text class="text-xs text-faint font-semibold px-2 pt-2 pb-1">{group().provider}</Text>
            <Each of={group().models} key={(m) => modelValue(m)}>
              {(m) => (
                <OptionRow
                  title={m().id}
                  description={m().name && m().name !== m().id ? m().name : undefined}
                  truncateDescription
                  selected={props.value() === modelValue(m())}
                  testID={"model-option-" + modelValue(m())}
                  onPress={() => pick(modelValue(m()))}
                />
              )}
            </Each>
          </View>
        )}
      </Each>
      <If when={groups().length === 0}>
        <Text class="text-xs text-muted-foreground px-2 py-3" style={{ width: "100%" }}>{t("settings.models.noMatchingModels")}</Text>
      </If>
    </ChoicePopover>
  );
}
