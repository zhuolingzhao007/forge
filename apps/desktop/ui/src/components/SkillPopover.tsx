import { effect, Scroll, Text, View } from "nsh";
import { Popover } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { Btn, Chip } from "../ui/primitives";

/** Per-conversation explicit skill picker shown in the composer footer. */
export function SkillPopover(props: {
  state: AppState;
  value: () => string[];
  onToggle: (id: string) => void;
  onClear?: () => void;
  open: () => boolean;
  setOpen: (v: boolean) => void;
  disabled?: boolean;
}) {
  const s = props.state;
  const selected = () => props.value();
  const isSelected = (id: string) => selected().includes(id);
  const label = () => {
    const ids = selected();
    if (ids.length === 0) return "自动";
    if (ids.length === 1) return ids[0];
    return `${ids[0]} +${ids.length - 1}`;
  };
  effect(() => {
    if (props.open()) void s.loadSkills();
  });
  effect(() => {
    if (props.disabled && props.open()) props.setOpen(false);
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
      popupClass="bg-surface border border-border rounded-[10px] p-1.5 transition duration-150"
      popupStartingClass="opacity-0 translate-y-1"
      popupEndingClass="opacity-0 translate-y-1"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class={
            "flex-row items-center gap-1 h-[28px] rounded-[8px] px-[5px] transition duration-150 " +
            (props.disabled
              ? "opacity-55"
              : "active:scale-[0.98] hover:bg-surface hover:shadow-[0_1px_2px_rgba(16,24,40,0.06)]")
          }
          role="button"
          accessibilityLabel={`选择技能：${label()}`}
          testID="composer-skill-trigger"
        >
          <View class={selected().length > 0 ? "text-accent" : "text-faint"}>
            <Icon name="sparkles" size={12} />
          </View>
          <Text class="text-[10.5px] text-faint">技能</Text>
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 600, maxWidth: 120, overflow: "hidden" }}>
            {label()}
          </Text>
          <View class="text-faint">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col" style={{ width: 320 }}>
        <View class="flex-row items-center gap-2 px-2 pt-[5px] pb-[3px]">
          <Text class="text-faint uppercase tracking-[0.05em] flex-1" style={{ fontSize: 11, fontWeight: 600 }}>
            本次对话技能（可多选）
          </Text>
          <If when={selected().length > 0 && !!props.onClear}>
            <Btn variant="pill" onPress={() => props.onClear && props.onClear()} testID="skill-clear-selection">
              <Text class="text-[10.5px] text-danger" style={{ fontWeight: 550 }}>清空</Text>
            </Btn>
          </If>
        </View>
        <Scroll class="flex-col" style={{ maxHeight: 280 }}>
          <Btn variant="item" active={selected().length === 0} onPress={() => props.onClear && props.onClear()} testID="skill-option-auto">
            <View class="flex-col flex-1" style={{ minWidth: 0 }}>
              <Text class="text-[12.5px] text-foreground">自动</Text>
              <Text class="text-[11px] text-muted-foreground">按 Agent 绑定或阶段自动选择技能</Text>
            </View>
            <If when={selected().length === 0}>
              <View class="text-accent">
                <Icon name="check" size={13} />
              </View>
            </If>
          </Btn>
          <Each of={s.skills()} key={(skill) => skill.id}>
            {(skill) => (
              <Btn
                variant="item"
                active={isSelected(skill().id)}
                onPress={() => props.onToggle(skill().id)}
                testID={"skill-option-" + skill().id}
              >
                <View class="flex-col flex-1" style={{ minWidth: 0 }}>
                  <View class="flex-row items-center gap-1.5">
                    <Text class="font-mono text-[12px] text-foreground truncate" style={{ fontWeight: 550 }}>
                      {skill().id}
                    </Text>
                    <If when={skill().source === "overlay"}>
                      <Chip label="数据目录" tone="accent" />
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground truncate">
                    {skill().description || (skill().phases.length > 0 ? skill().phases.join(", ") : "所有阶段")}
                  </Text>
                </View>
                <View class={isSelected(skill().id) ? "text-accent" : "text-faint"}>
                  <Icon name={isSelected(skill().id) ? "check" : "circle"} size={13} />
                </View>
              </Btn>
            )}
          </Each>
          <If when={s.skills().length === 0}>
            <Text class="text-[11.5px] text-muted-foreground px-2 py-1.5">
              还没有技能。可在侧栏「工程 → 技能」中新建。
            </Text>
          </If>
        </Scroll>
        <Text class="text-[10.5px] text-faint px-2 pt-1 pb-0.5" style={{ lineHeight: 15 }}>
          选中的技能会在本次对话每次请求时优先注入；也可以输入 /skill &lt;id&gt; &lt;请求&gt; 快速指定。
        </Text>
      </View>
    </Popover>
  );
}
