import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import { Btn, Chip } from "../../ui/primitives";
import { Disclosure } from "../../ui/Disclosure";
import { AnimatedIcon, SwitchView } from "../../ui/MotionView";
import { t } from "../../i18n";

export function OutcomeCard(props: {
  status: "completed" | "failed" | "cancelled" | "paused";
  title: () => string;
  summary: () => string;
  files: () => string[];
  onOpenFile?: (path: string) => void;
  extraAction?: () => void;
  extraActionLabel?: string;
  testID?: string;
}) {
  const open = signal(true);
  const ok = () => props.status === "completed";
  const danger = () => props.status === "failed";
  const borderClass = () => "border-border bg-surface";
  const iconName = () => (ok() ? "circle-check" : danger() ? "circle-alert" : "circle");
  const iconTone = () => (ok() ? "text-success" : danger() ? "text-danger" : "text-muted-foreground");

  return (
    <Disclosure open={open()} class={"flex-col rounded-[12px] border px-4 py-3.5 gap-3 " + borderClass()} testID={props.testID} content={
      <View class="flex-col gap-3">
      <If when={props.summary() !== ""}>
        <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 20 }}>
          {props.summary()}
        </Text>
      </If>
      <If when={props.files().length > 0}>
        <View class="flex-row flex-wrap items-center gap-2">
          <Each of={props.files()} key={(f) => f}>
            {(f) => (
              <Btn
                variant="pill"
                onPress={() => {
                  if (props.onOpenFile) props.onOpenFile(f());
                }}
                testID={"outcome-file-" + f()}
                style={{ height: 28 }}
              >
                <Icon name="file" size={11} />
                <Text class="font-mono text-[11.5px] text-foreground">{f()}</Text>
              </Btn>
            )}
          </Each>
        </View>
      </If>
      <If when={!!props.extraAction && props.status === "completed"}>
        <View class="flex-row items-center gap-2">
          <Text class="text-[11.5px] text-muted-foreground">{t("chat.continueRequestsHint")}</Text>
        </View>
      </If>
      </View>
    }>
      <View class="flex-row items-center gap-2">
        <View class={iconTone()}>
          <AnimatedIcon name={iconName()} identity={props.status} size={15} />
        </View>
        <SwitchView identity={props.status} class="flex-1">
        <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 650 }}>
          {props.title()}
        </Text>
        </SwitchView>
        <Btn variant="icon-sm" accessibilityLabel={open() ? t("action.collapseDeliverables") : t("action.expandDeliveryResult")} testID="outcome-toggle" onPress={() => open.update((value) => !value)}>
          <AnimatedIcon name={open() ? "chevron-up" : "chevron-down"} identity={open()} size={13} />
        </Btn>
      </View>
    </Disclosure>
  );
}
