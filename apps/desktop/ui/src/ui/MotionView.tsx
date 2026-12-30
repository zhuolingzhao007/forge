import { cleanup, createMotion, effect, View, type JSX, type MotionSpec, type ViewStyle } from "nsh";
import { Icon } from "ui-native";
import { GLYPH_IN, RISE_IN } from "./motion";

/** Plays once per mounted identity; callers decide whether content is new. */
export function EntryView(props: {
  preset?: MotionSpec;
  enabled?: boolean;
  class?: string;
  style?: ViewStyle;
  testID?: string;
  children?: JSX.Element;
}) {
  const entry = props.enabled === false ? undefined : createMotion({ enter: props.preset ?? RISE_IN });
  cleanup(() => entry?.stop());
  return (
    <View class={props.class} style={{ ...props.style, ...entry?.style }} testID={props.testID}>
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
  const glyph = createMotion();
  let previous = props.identity;
  effect(() => {
    const next = props.identity;
    if (next === previous) return;
    previous = next;
    void glyph.play(GLYPH_IN);
  });
  cleanup(() => glyph.stop());
  return (
    <View class={props.class} style={{ ...props.style, ...glyph.style }} testID={props.testID}>
      <Icon name={props.name} size={props.size ?? 14} />
    </View>
  );
}
