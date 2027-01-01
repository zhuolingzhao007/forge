import { effect, signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import { ChoicePopover, OptionRow } from "../../ui/choice";
import { Btn } from "../../ui/primitives";
import { t } from "../../i18n";

const OPTIONS = [
  { level: "L1", titleKey: "verify.quickOptionTitle", descKey: "verify.quickOptionDesc" },
  { level: "L2", titleKey: "verify.fullOptionTitle", descKey: "verify.fullOptionDesc" },
] as const;

/** Human-readable check menu ("Quick checks" / "Include tests") for chat turn verification. */
export function VerifyActions(props: {
  busy: () => boolean;
  disabled?: () => boolean;
  onRun: (level: string) => void;
  label?: string;
  testID?: string;
}) {
  const open = signal(false);
  effect(() => {
    if (props.busy()) open.set(false);
  });
  const pick = (level: string) => {
    open.set(false);
    if (!props.busy() && !(props.disabled && props.disabled())) props.onRun(level);
  };
  return (
    <ChoicePopover
      open={open()}
      onOpenChange={(next) => {
        if ((props.busy() || (props.disabled && props.disabled())) && next) return;
        open.set(next);
      }}
      placement="top"
      align="end"
      width={270}
      title={t("verify.checkScopeTitle")}
      footerNote={t("verify.workspaceScopeNote")}
      trigger={
        <Btn
          variant="pill"
          size="sm"
          disabled={props.busy() || (props.disabled ? props.disabled() : false)}
          testID={props.testID || "turn-verify-trigger"}
        >
          <View class="flex-row items-center gap-1.5">
            <View class="text-muted-foreground">
              <Icon name={props.busy() ? "loader-circle" : "circle-check"} size={12} />
            </View>
            <Text class="text-xs text-foreground font-medium">
              {props.busy() ? t("status.verifyingTitle") : props.label || t("verify.rerunAction")}
            </Text>
            <View class="text-muted-foreground">
              <Icon name="chevron-down" size={11} />
            </View>
          </View>
        </Btn>
      }
    >
      <Each of={OPTIONS} key={(o) => o.level}>
        {(o) => (
          <OptionRow
            title={t(o().titleKey)}
            description={t(o().descKey)}
            disabled={props.busy()}
            testID={"turn-verify-option-" + o().level}
            onPress={() => pick(o().level)}
          />
        )}
      </Each>
    </ChoicePopover>
  );
}
