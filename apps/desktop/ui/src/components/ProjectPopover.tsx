import { effect, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { Project } from "../types";
import { shortPath } from "../ui/format";
import { ChoicePopover, OptionRow } from "../ui/choice";
import { IconBtn } from "../ui/primitives";
import { COLOR_MOTION_CLASS, DETAIL_IN } from "../ui/motion";
import { SwitchView } from "../ui/MotionView";
import { t } from "../i18n";

/** Per-conversation project switcher embedded in the composer footer. */
export function ProjectPopover(props: {
  state: AppState;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const s = props.state;
  const orderedProjects = () => {
    const all = s.projects();
    const cur = s.project();
    if (!cur) return all;
    return [...all.filter((p) => p.id === cur.id), ...all.filter((p) => p.id !== cur.id)];
  };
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
    <ChoicePopover
      open={props.open()}
      onOpenChange={(open) => {
        if (props.disabled && open) return;
        props.setOpen(open);
      }}
      placement="top"
      align="start"
      width={320}
      listMaxHeight={264}
      title={t("chat.currentProject")}
      headerMeta={s.project()?.name}
      headerExtra={
        <If when={!!s.project()}>
          <OptionRow
            icon="layers"
            showCheck={false}
            title={t("project.setupTitle")}
            testID="project-setup"
            onPress={() => {
              props.setOpen(false);
              s.openProjectPanel("structure");
            }}
          />
        </If>
      }
      footer={
        <OptionRow
          icon="folder"
          showCheck={false}
          title={t("action.chooseFolder")}
          testID="open-folder"
          onPress={() => {
            props.setOpen(false);
            void s.openProject();
          }}
        />
      }
      footerNote={t("project.switchProjectChatHint")}
      trigger={
        <View
          class={"flex-row items-center gap-1.5 rounded-lg px-2 h-7 " + (s.project() ? "text-muted-foreground" : "text-warning") + (props.disabled ? " opacity-50" : " hover:bg-surface " + COLOR_MOTION_CLASS)}
          role="button"
          accessibilityLabel={t("action.switchProjectLabel")}
          testID="composer-project-trigger"
          style={{ flexShrink: 0, minWidth: 0, overflow: "hidden" }}
        >
          <View class={"shrink-0 " + (s.project() ? "text-faint" : "text-warning")}>
            <Icon name="folder" size={13} />
          </View>
          <SwitchView identity={s.project()?.id ?? "none"} preset={DETAIL_IN} style={{ flexShrink: 1, minWidth: 0 }}>
            <Text class="text-xs text-foreground font-medium truncate" style={{ maxWidth: 120 }}>
              {s.project() ? s.project()!.name : t("project.selectProject")}
            </Text>
          </SwitchView>
          <View class="shrink-0 text-faint">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <Each of={orderedProjects()} key={(p) => p.id}>
        {(p) => (
          <View class="w-full flex-row items-center gap-1">
            <View class="flex-1 min-w-0">
              <OptionRow
                title={p().name}
                description={shortPath(p().root)}
                truncateDescription
                selected={s.project()?.id === p().id}
                testID={"project-select-" + p().id}
                onPress={() => pick(p())}
              />
            </View>
            <IconBtn
              name="trash-2"
              size={13}
              label={t("project.removeProjectLabel", { name: p().name })}
              testID={"project-remove-" + p().id}
              disabled={props.disabled}
              onPress={() => {
                props.setOpen(false);
                s.requestRemoveProject(p());
              }}
            />
          </View>
        )}
      </Each>
      <If when={orderedProjects().length === 0}>
        <Text class="px-2 py-2 text-xs text-muted-foreground">{t("project.noOpenedProjects")}</Text>
      </If>
    </ChoicePopover>
  );
}
