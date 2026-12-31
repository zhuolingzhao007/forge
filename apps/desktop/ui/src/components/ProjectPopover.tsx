import { effect, Text, View } from "nsh";
import { Popover } from "../ui/overlays";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { Project } from "../types";
import { shortPath } from "../ui/format";
import { Btn } from "../ui/primitives";
import { CONTROL_MOTION_CLASS, DETAIL_IN } from "../ui/motion";
import { AnimatedIcon, SwitchView } from "../ui/MotionView";
import { t } from "../i18n";

/** Per-conversation project switcher embedded in the composer footer. */
export function ProjectPopover(props: {
  state: AppState;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const s = props.state;
  const pick = (p: Project) => {
    if (props.disabled) return;
    props.setOpen(false);
    s.selectProject(p);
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
            (props.disabled ? "opacity-55 " : "hover:bg-surface hover:shadow-[0_1px_2px_rgba(16,24,40,0.06)] ") +
            (s.project() ? "text-muted-foreground" : "text-warning")
          }
          role="button"
          accessibilityLabel={t("action.switchProjectLabel")}
          testID="composer-project-trigger"
          style={{ flexShrink: 0, minWidth: 0, overflow: "hidden" }}
        >
          <View class={"shrink-0 " + (s.project() ? "text-faint" : "text-warning")}>
            <Icon name="folder" size={12} />
          </View>
          <SwitchView identity={s.project()?.id ?? "none"} preset={DETAIL_IN} style={{ flexShrink: 0 }}>
          <Text class="text-[11.5px] truncate" style={{ fontWeight: 600, maxWidth: 110, minWidth: 0, overflow: "hidden" }}>
            {s.project() ? s.project()!.name : t("project.selectProject")}
          </Text>
          </SwitchView>
          <View class={"shrink-0 text-faint transition-transform duration-[180ms] motion-reduce:transition-none " + (props.open() ? "rotate-180" : "rotate-0")}>
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 320 }}>
        <If when={!!s.project()}>
          <Btn variant="item" onPress={() => { props.setOpen(false); s.openProjectPanel("structure"); }} testID="project-setup">
            <Icon name="layers" size={14} />
            <Text class="flex-1 text-[13px] text-foreground">{t("project.setupTitle")}</Text>
            <Text class="text-[11px] text-muted-foreground truncate">{s.project()?.name}</Text>
          </Btn>
        </If>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          {t("chat.currentProject")}
        </Text>
        <Each of={s.projects()} key={(p) => p.id}>
          {(p) => (
            <Btn
              variant="item"
              active={s.project()?.id === p().id}
              onPress={() => pick(p())}
              testID={"project-select-" + p().id}
            >
              <View class={"transition duration-[180ms] motion-reduce:transition-none " + (s.project()?.id === p().id ? "opacity-100 scale-100" : "opacity-0 scale-[0.7]")} style={{ width: 12 }}>
                <AnimatedIcon identity={s.project()?.id === p().id} name="check" size={12} />
              </View>
              <Text class="text-[13px] text-foreground flex-1 truncate">{p().name}</Text>
              <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 170 }}>
                {shortPath(p().root)}
              </Text>
            </Btn>
          )}
        </Each>
        <If when={s.projects().length === 0}>
          <Text class="text-[12px] text-muted-foreground px-2 py-2">{t("project.noOpenedProjects")}</Text>
        </If>
        <Text class="text-faint uppercase tracking-[0.05em] px-2 pt-[5px] pb-[3px]" style={{ fontSize: 11, fontWeight: 600 }}>
          {t("project.openOtherProject")}
        </Text>
        <Btn variant="item" onPress={() => { props.setOpen(false); void s.openProject(); }} testID="open-folder">
          <Icon name="folder" size={14} />
          <Text class="flex-1 text-[13px] text-foreground">{t("action.chooseFolder")}</Text>
        </Btn>
        <Text class="text-[10.5px] text-faint px-2 pt-1.5 pb-0.5" style={{ lineHeight: 15 }}>
          {t("project.switchProjectChatHint")}
        </Text>
      </View>
    </Popover>
  );
}
