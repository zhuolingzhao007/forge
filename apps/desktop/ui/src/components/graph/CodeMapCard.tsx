import { Text, View, reduceMotion } from "nsh";
import { Icon } from "ui-native";
import type { CodeMapNode } from "../../api/generated";
import { CODE_MAP_OTHER_ID, type CodeMapBox } from "../../lib/codeMapLayout";
import { codeMapNodeLabel } from "../../lib/codeMapModel";
import {
  badgeBg,
  cardBorderColor,
  cardDividerColor,
  layerAccentColor,
  type CodeMapBaseColors,
} from "../../lib/codeMapPalette";
import { t } from "../../i18n";
import { Btn, Chip } from "../../ui/primitives";
import { MOTION } from "../../ui/motion";

/** Refined card: layer accent rail, stadium kind badge, fixed 2-line summary window, divided footer. */
export function CodeMapNodeCard(props: {
  node: CodeMapNode;
  box: CodeMapBox;
  summary: string;
  selected: boolean;
  neighbor: boolean;
  colors: CodeMapBaseColors;
  onSelect: (id: string) => void;
  onDrill: (path: string) => void;
}) {
  const canDrill = () => props.node.kind !== "file" && props.node.id !== CODE_MAP_OTHER_ID;
  const accent = () => layerAccentColor(props.colors, props.node.layer);
  const kindLabel = () =>
    props.node.kind === "module"
      ? t("graph.mapKindModule")
      : props.node.kind === "group"
        ? t("graph.mapKindGroup")
        : t("graph.mapKindFile");

  return (
    <View
      testID={"code-map-card-" + props.node.id}
      class="flex-col rounded-[12px] overflow-hidden"
      style={{
        position: "absolute",
        left: props.box.x,
        top: props.box.y,
        width: props.box.w,
        height: props.box.h,
        backgroundColor: props.colors.card,
        borderWidth: props.selected ? 2 : 1,
        borderColor: cardBorderColor(props.colors, { selected: props.selected, neighbor: props.neighbor }),
        boxShadow: props.selected ? undefined : "0 2px 6px rgba(0, 0, 0, 0.05)",
        transitionProperty: "border-color",
        transitionDuration: reduceMotion() ? 0 : MOTION.fast,
      }}
    >
      <View
        style={{
          position: "absolute",
          left: 0,
          top: 0,
          bottom: 0,
          width: 3,
          backgroundColor: accent(),
        }}
      />
      <View
        role="button"
        accessibilityLabel={codeMapNodeLabel(props.node)}
        testID={"code-map-node-" + props.node.id}
        onPress={() => props.onSelect(props.node.id)}
        class="flex-1 flex-col"
        style={{ paddingLeft: 11, paddingRight: 11, paddingTop: 9 }}
      >
        <View class="flex-row items-center justify-between" style={{ height: 18, minWidth: 0 }}>
          <View
            class="rounded-full items-center justify-center px-2"
            style={{ height: 17, backgroundColor: badgeBg(props.colors, props.node.layer) }}
          >
            <Text style={{ fontSize: 9.5, lineHeight: 13, fontWeight: 600, color: accent() }}>
              {kindLabel()}
            </Text>
          </View>
          <If when={props.node.cyclic}>
            <Chip label={t("graph.mapCyclic")} tone="warning" />
          </If>
        </View>
        <Text
          class={"truncate " + (props.selected ? "text-accent" : "text-foreground")}
          style={{ fontSize: 13, lineHeight: 18, fontWeight: 650, marginTop: 4 }}
        >
          {codeMapNodeLabel(props.node)}
        </Text>
        <Text
          class="font-mono text-muted-foreground truncate"
          style={{ fontSize: 10, lineHeight: 14, marginTop: 1 }}
        >
          {props.node.path}
        </Text>
        <View testID={"code-map-summary-" + props.node.id} class="overflow-hidden" style={{ height: 30, flexShrink: 0, marginTop: 3 }}>
          <Text class="text-muted-foreground" style={{ fontSize: 11, lineHeight: 15 }}>
            {props.summary}
          </Text>
        </View>
      </View>
      <View
        testID={"code-map-divider-" + props.node.id}
        style={{
          height: 1,
          flexShrink: 0,
          marginLeft: 11,
          marginRight: 10,
          backgroundColor: cardDividerColor(props.colors),
        }}
      />
      <View
        testID={"code-map-footer-" + props.node.id}
        class="flex-row items-center justify-between"
        style={{ height: 31, flexShrink: 0, marginLeft: 11, marginRight: 9 }}
      >
        <View class="flex-row items-center gap-1 text-muted-foreground">
          <Icon name="file" size={11} />
          <Text class="text-muted-foreground" style={{ fontSize: 10.5, lineHeight: 14 }}>
            {t("graph.mapFilesCount", { n: props.node.file_count })}
          </Text>
        </View>
        <If when={canDrill()}>
          <Btn
            variant="pill"
            size="xs"
            class="px-2"
            onPress={() => props.onDrill(props.node.path)}
            testID={"code-map-drill-" + props.node.id}
          >
            <Text class="text-[10.5px] text-foreground" style={{ fontWeight: 550 }}>
              {t("graph.mapDrill")}
            </Text>
            <Icon name="chevron-right" size={11} />
          </Btn>
        </If>
      </View>
    </View>
  );
}
