import { View } from "nsh";
import type { JSX, ViewStyle } from "nsh";
import { Collapsible } from "nsh/base";

/**
 * With `content` prop: `children` is the always-visible card header and `content` collapses.
 * Without `content` prop: `children` IS the collapsible body, mounted only while open so a
 * closed disclosure never leaves borders or padding behind.
 */
export function Disclosure(props: {
  open: boolean;
  animate?: boolean;
  class?: string;
  style?: ViewStyle;
  testID?: string;
  content?: JSX.Element;
  children?: JSX.Element;
}) {
  if (props.content === undefined) {
    return (
      <Collapsible
        open={props.open}
        reveal={props.animate !== false}
        testID={props.testID}
        content={<View class={props.class} style={props.style}>{props.children}</View>}
      />
    );
  }
  return (
    <Collapsible
      open={props.open}
      reveal={props.animate !== false}
      class={props.class}
      style={props.style}
      testID={props.testID}
      content={props.content}
    >
      {props.children}
    </Collapsible>
  );
}
