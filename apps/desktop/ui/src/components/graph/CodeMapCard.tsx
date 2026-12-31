import { Text, View } from "nsh";
import type { CodeMapNode } from "../../api/generated";
import { CODE_MAP_OTHER_ID, type CodeMapBox } from "../../lib/codeMapLayout";
import { codeMapNodeLabel } from "../../lib/codeMapModel";
import { t } from "../../i18n";
import { Btn, Chip } from "../../ui/primitives";

/** Module/group/file card on the Code Map board. */
export function CodeMapNodeCard(props: {
  node: CodeMapNode;
  box: CodeMapBox;
  summary: string;
  selected: boolean;
  neighbor: boolean;
  onSelect: (id: string) => void;
  onDrill: (path: string) => void;
}) {
  const canDrill = () => props.node.kind !== "file" && props.node.id !== CODE_MAP_OTHER_ID;
  return (
    <View
      class={
        "flex-col rounded-[10px] border bg-surface overflow-hidden " +
        (props.selected || props.neighbor ? "border-accent" : "border-border")
      }
      style={{
        position: "absolute",
        left: props.box.x,
        top: props.box.y,
        width: props.box.w,
        height: props.box.h,
      }}
    >
      <View
        role="button"
        accessibilityLabel={codeMapNodeLabel(props.node)}
        testID={"code-map-node-" + props.node.id}
        onPress={() => props.onSelect(props.node.id)}
        class="flex-1 flex-col gap-[3px] px-2.5 pt-2"
      >
        <View class="flex-row items-center gap-1" style={{ minWidth: 0 }}>
          <Text
            class={"flex-1 truncate " + (props.selected ? "text-accent" : "text-foreground")}
            style={{ fontSize: 12, fontWeight: 650 }}
          >
            {codeMapNodeLabel(props.node)}
          </Text>
          <If when={props.node.cyclic}>
            <Chip label={t("graph.mapCyclic")} tone="warning" />
          </If>
        </View>
        <Text class="font-mono text-[10px] text-muted-foreground truncate">{props.node.path}</Text>
        <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 15, minHeight: 30 }}>
          {props.summary}
        </Text>
      </View>
      <View class="flex-row items-center gap-1.5 px-2.5 pb-2">
        <Text class="text-[10px] text-faint flex-1 truncate">
          {t("graph.mapFilesCount", { n: props.node.file_count })}
        </Text>
        <If when={canDrill()}>
          <Btn
            variant="pill"
            style={{ height: 24 }}
            onPress={() => props.onDrill(props.node.path)}
            testID={"code-map-drill-" + props.node.id}
          >
            <Text class="text-[10.5px] text-foreground">{t("graph.mapDrill")}</Text>
          </Btn>
        </If>
      </View>
    </View>
  );
}
