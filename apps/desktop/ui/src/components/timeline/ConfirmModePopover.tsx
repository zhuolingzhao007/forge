import { Text, View, signal } from "nsh";
import { Popover } from "nsh/base";
import { Icon } from "ui-native";
import { confirmModeLabel, type ConfirmMode } from "../../lib/timeline";
import { Btn } from "../../ui/primitives";

const OPTIONS: { value: ConfirmMode; title: string; desc: string; badge?: string }[] = [
  {
    value: "auto",
    title: "全自动执行",
    desc: "计划和任务直接执行，不打断你；只有异常无法自愈时才通知。",
    badge: "省心",
  },
  {
    value: "key",
    title: "关键节点确认",
    desc: "首次执行前确认一次计划，后续补充需求、修复重试和交付直接推进。",
    badge: "推荐",
  },
  {
    value: "strict",
    title: "逐步确认",
    desc: "每次计划变更、验收确认都等你手动通过后继续。",
  },
];

export function ConfirmModePopover(props: {
  value: () => ConfirmMode;
  onChange: (mode: ConfirmMode) => void;
  testID?: string;
}) {
  const open = signal(false);
  return (
    <Popover
      open={open()}
      onOpenChange={(e) => open.set(e.open)}
      placement="bottom"
      align="end"
      offset={6}
      popupClass="bg-surface border border-border rounded-[10px] p-1.5"
      popupStyle={{ boxShadow: "0 8px 24px rgba(16,24,40,0.12), 0 2px 6px rgba(16,24,40,0.06)" }}
      trigger={
        <View
          class="flex-row items-center gap-1.5 h-[28px] rounded-[8px] px-2 border border-border bg-surface hover:bg-surface-2 transition duration-150"
          role="button"
          accessibilityLabel={"确认频率：" + confirmModeLabel(props.value())}
          testID={props.testID || "mission-confirm-mode-trigger"}
        >
          <View class="text-muted-foreground">
            <Icon name="shield-check" size={12} />
          </View>
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {confirmModeLabel(props.value())}
          </Text>
          <View class="text-faint">
            <Icon name="chevron-down" size={11} />
          </View>
        </View>
      }
    >
      <View class="flex-col gap-1" style={{ width: 320 }}>
        <Text class="text-faint text-[10.5px] px-2 pt-1 pb-0.5" style={{ fontWeight: 600 }}>
          什么时候需要我确认
        </Text>
        <Each of={OPTIONS} key={(o) => o.value}>
          {(o) => (
            <View class="flex-col">
              <Btn
                variant="item"
                active={props.value() === o().value}
                onPress={() => {
                  props.onChange(o().value);
                  open.set(false);
                }}
                testID={"confirm-mode-option-" + o().value}
              >
                <View class="flex-1 flex-col gap-0.5" style={{ alignItems: "flex-start" }}>
                  <View class="flex-row items-center gap-2">
                    <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{o().title}</Text>
                    <If when={!!o().badge}>
                      <View class="rounded-[4px] bg-accent-weak px-1.5 py-0.5">
                        <Text class="text-[10px] text-accent">{o().badge || ""}</Text>
                      </View>
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{o().desc}</Text>
                </View>
              </Btn>
            </View>
          )}
        </Each>
      </View>
    </Popover>
  );
}
