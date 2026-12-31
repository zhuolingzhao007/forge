import { Text, View, signal } from "nsh";
import { Popover } from "../../ui/overlays";
import { Icon } from "ui-native";
import { confirmModeLabel, type ConfirmMode } from "../../lib/timeline";
import { CONFIRM_MODE_GUIDE } from "../../lib/teamConcepts";
import { Btn } from "../../ui/primitives";
import { CONTROL_MOTION_CLASS } from "../../ui/motion";
import { t } from "../../i18n";

const OPTIONS = CONFIRM_MODE_GUIDE.map((o) => ({ value: o.value as ConfirmMode, title: o.title, desc: o.desc, badge: o.badge }));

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
          class={"flex-row items-center gap-1.5 h-[28px] rounded-[8px] px-2 border border-border bg-surface hover:bg-surface-2 " + CONTROL_MOTION_CLASS}
          role="button"
          accessibilityLabel={t("mission.confirmFrequency", { mode: confirmModeLabel(props.value()) })}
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
          {t("settings.approval.whenToConfirmLabel")}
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
                    <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{t(o().title)}</Text>
                    <If when={!!o().badge}>
                      <View class="rounded-[4px] bg-accent-weak px-1.5 py-0.5">
                        <Text class="text-[10px] text-accent">{o().badge ? t(o().badge!) : ""}</Text>
                      </View>
                    </If>
                  </View>
                  <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(o().desc)}</Text>
                </View>
              </Btn>
            </View>
          )}
        </Each>
      </View>
    </Popover>
  );
}
