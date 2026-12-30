import { cleanup, createMotion, effect, View, type JSX, type MotionSpec, type ViewStyle } from "nsh";
import { Icon } from "ui-native";
import { DETAIL_IN, GLYPH_IN, RISE_IN } from "./motion";

/** Plays once per mounted identity; callers decide whether content is new. */
export function EntryView(props: {
  preset?: MotionSpec;
  enabled?: boolean;
  delay?: number;
  class?: string;
  style?: ViewStyle;
  testID?: string;
  children?: JSX.Element;
}) {
  const entry = props.enabled === false ? undefined : createMotion({
    enter: props.preset ?? RISE_IN,
    delay: Math.min(150, Math.max(0, props.delay ?? 0)),
  });
  cleanup(() => entry?.stop());
  return (
    <View class={props.class} style={{ ...props.style, ...entry?.style }} testID={props.testID}>
      {props.children}
    </View>
  );
}

/** Keeps editors and scroll containers mounted while a selection or phase changes. */
export function SwitchView(props: {
  identity: string | number | boolean;
  preset?: MotionSpec;
  class?: string;
  style?: ViewStyle;
  testID?: string;
  children?: JSX.Element;
}) {
  const glyph = createMotion();
  let previous = props.identity;
  effect(() => {
    const next = props.identity;
    if (next === previous) return;
    previous = next;
    void glyph.play(props.preset ?? DETAIL_IN);
  });
  cleanup(() => glyph.stop());
  return (
    <View class={props.class} style={{ ...props.style, ...glyph.style }} testID={props.testID}>
      {props.children}
    </View>
  );
}

/** Swaps a status glyph without remounting its action or moving its neighbors. */
export function AnimatedIcon(props: {
  name: string;
  identity: string | number | boolean;
  size?: number;
  class?: string;
  style?: ViewStyle;
  testID?: string;
}) {
  return (
    <SwitchView identity={props.identity} preset={GLYPH_IN} class={props.class} style={props.style} testID={props.testID}>
      <Icon name={props.name} size={props.size ?? 14} />
    </SwitchView>
  );
}
