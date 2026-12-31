import { Text, View } from "nsh";
import { Chip, ListRow } from "../../ui/primitives";

/** Clickable inspector/search row built on the shared `ui/ListRow` control. */
export function CodeMapLinkRow(props: {
  label: string;
  detail?: string;
  badge?: string;
  testID: string;
  onPress: () => void;
}) {
  return (
    <ListRow testID={props.testID} accessibilityLabel={props.label} onPress={props.onPress}>
      <View class="flex-row items-center gap-2 w-full" style={{ minWidth: 0 }}>
        <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{props.label}</Text>
        <If when={props.detail !== undefined && props.detail !== ""}>
          <Text class="font-mono text-[10.5px] text-muted-foreground truncate">{props.detail || ""}</Text>
        </If>
        <If when={props.badge !== undefined && props.badge !== ""}>
          <Chip label={props.badge || ""} />
        </If>
      </View>
    </ListRow>
  );
}
