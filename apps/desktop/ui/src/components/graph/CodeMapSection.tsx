import type { JSX } from "nsh";
import { Text, View } from "nsh";
import { Chip } from "../../ui/primitives";

/** Card container for one section of the Code Map inspector. */
export function CodeMapSection(props: {
  title?: string;
  count?: number;
  action?: JSX.Element;
  children?: JSX.Element;
}) {
  return (
    <View class="rounded-[10px] border border-border bg-background p-2.5 flex-col gap-1.5">
      <If when={props.title !== undefined && props.title !== ""}>
        <View class="flex-row items-center gap-1.5 px-1 pb-1">
          <Text class="text-[12px] text-foreground flex-1" style={{ fontWeight: 600 }}>
            {props.title || ""}
          </Text>
          <If when={props.count !== undefined}>
            <Chip label={`${props.count ?? 0}`} />
          </If>
          {props.action}
        </View>
      </If>
      {props.children}
    </View>
  );
}
