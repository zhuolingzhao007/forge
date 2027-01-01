import { cleanup, Clipboard, signal, Text } from "nsh";
import { Btn } from "./primitives";
import { AnimatedIcon } from "./MotionView";
import { t } from "../i18n";

/** Small explicit copy affordance for a message or block of text. */
export function CopyButton(props: { text: () => string; label?: string; testID?: string }) {
  const copied = signal(false);
  let timer: number | undefined;
  cleanup(() => {
    if (timer !== undefined) clearTimeout(timer);
  });
  const copy = async () => {
    const value = props.text();
    if (!value) return;
    try {
      await Clipboard.writeText(value);
      copied.set(true);
      if (timer !== undefined) clearTimeout(timer);
      timer = setTimeout(() => copied.set(false), 1400);
    } catch {
      // Clipboard may be unavailable in a headless/test host.
    }
  };
  return (
    <Btn
      variant="pill"
      size="xs"
      onPress={() => void copy()}
      accessibilityLabel={props.label ? props.label : t("action.copy")}
      testID={props.testID}
      style={{ paddingLeft: 7, paddingRight: 7, gap: 4 }}
    >
      <AnimatedIcon name={copied() ? "check" : "copy"} identity={copied()} size={11} />
      <Text class="text-[10.5px] text-muted-foreground">{copied() ? t("common.copied") : props.label ? props.label : t("action.copy")}</Text>
    </Btn>
  );
}
