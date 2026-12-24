import { Text, View } from "nsh";
import { Icon } from "ui-native";
import { Btn, Chip } from "../../ui/primitives";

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
  const ok = () => props.status === "completed";
  const danger = () => props.status === "failed";
  const borderClass = () => (ok() ? "border-success bg-surface" : danger() ? "border-danger bg-surface" : "border-border bg-surface");
  const iconName = () => (ok() ? "circle-check" : danger() ? "circle-alert" : "circle");
  const iconTone = () => (ok() ? "text-success" : danger() ? "text-danger" : "text-muted-foreground");

  return (
    <View class={"flex-col rounded-[12px] border px-4 py-3.5 gap-3 " + borderClass()} testID={props.testID}>
      <View class="flex-row items-center gap-2">
        <View class={iconTone()}>
          <Icon name={iconName()} size={15} />
        </View>
        <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 650 }}>
          {props.title()}
        </Text>
      </View>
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
          <Chip label="可在下方继续提新要求" tone="accent" />
        </View>
      </If>
    </View>
  );
}
