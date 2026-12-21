import { Clipboard, signal, Text } from "nsh";
import { Icon } from "ui-native";
import { Btn } from "./primitives";

/** Small explicit copy affordance for a message or block of text. */
export function CopyButton(props: { text: () => string; label?: string; testID?: string }) {
  const copied = signal(false);
  let timer: number | undefined;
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
      onPress={() => void copy()}
      accessibilityLabel={props.label || "复制"}
      testID={props.testID}
      style={{ height: 24, paddingLeft: 7, paddingRight: 7, gap: 4 }}
    >
      <Icon name={copied() ? "check" : "copy"} size={11} />
      <Text class="text-[10.5px] text-muted-foreground">{copied() ? "已复制" : props.label || "复制"}</Text>
    </Btn>
  );
}
