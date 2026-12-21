import { Text, View } from "nsh";
import { Popover } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { Project } from "../types";
import { shortPath } from "../ui/format";
import { Btn } from "../ui/primitives";

/** Shared project switcher used in the title bar and inside the composer. */
export function ProjectPopover(props: {
  state: AppState;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  variant?: "topbar" | "composer";
}) {
  const s = props.state;
  const compact = () => props.variant === "composer";
  const pick = (p: Project) => {
    props.setOpen(false);
    if (s.project()?.id === p.id) return;
    s.selectProject(p);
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
          class={
            compact()
              ? "flex-row items-center gap-1.5 h-[28px] rounded-[8px] border px-2 transition duration-150 active:scale-[0.98] " +
                (s.project()
                  ? "border-transparent text-muted-foreground hover:border-border hover:bg-surface-2"
                  : "border-warning bg-warning-weak text-warning")
              : "flex-row items-center gap-2 h-[36px] rounded-[10px] border bg-surface px-2 pr-2.5 transition duration-150 active:scale-[0.98] hover:border-border-strong hover:bg-surface-2 " +
                (s.project() ? "border-border" : "border-warning")
          }
          role="button"
          accessibilityLabel="切换项目"
          testID={compact() ? "composer-project-trigger" : "project-trigger"}
        >
          <If when={!compact()}>
            <View
              class={
                "items-center justify-center rounded-[7px] " +
                (s.project() ? "bg-accent-weak text-accent" : "bg-warning-weak text-warning")
              }
              style={{ width: 24, height: 24, flexShrink: 0 }}
            >
              <Icon name="folder" size={13} />
            </View>
            <View class="flex-col" style={{ minWidth: 0, maxWidth: 210 }}>
              <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
                {s.project() ? s.project()!.name : "选择项目"}
              </Text>
              <If when={s.project() !== null}>
                <Text class="text-[10.5px] text-faint truncate">{shortPath(s.project()!.root)}</Text>
              </If>
            </View>
            <View class="text-muted-foreground">
              <Icon name="chevron-down" size={12} />
            </View>
          </If>
          <If when={compact()}>
            <Icon name="folder" size={13} />
            <Text class="text-[11.5px] truncate" style={{ fontWeight: 550, maxWidth: 160 }}>
              {s.project() ? s.project()!.name : "选择项目"}
            </Text>
            <Icon name="chevron-down" size={11} />
          </If>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 320 }}>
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
              <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 170 }}>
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
