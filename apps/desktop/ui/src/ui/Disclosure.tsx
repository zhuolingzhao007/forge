import type { JSX, ViewStyle } from "nsh";
import { Collapsible } from "nsh/base";

/** Native Collapsible supplies reveal and retained content; nsh-shadcn currently exposes no reveal API. */
export function Disclosure(props: {
  open: boolean;
  animate?: boolean;
  class?: string;
  style?: ViewStyle;
  testID?: string;
  content?: JSX.Element;
  children?: JSX.Element;
}) {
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
