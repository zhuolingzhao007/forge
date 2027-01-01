import { EntryView } from "../../ui/MotionView";
import { CARD_IN, COLOR_MOTION_CLASS, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import type { FilesState } from "../../state/files";
import type { GraphState } from "../../state/graph";
import type { GraphContextItem, GraphReference } from "../../types";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";

function RefSection(props: {
  s: Pick<FilesState, "openFileReview">;
  title: string;
  empty: string;
  refs: () => GraphReference[];
  showRelation?: boolean;
}) {
  const refs = () => props.refs() || [];
  return (
    <EntryView preset={CARD_IN} class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3 py-3">
      <View class="flex-row items-center gap-1.5 pb-1">
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{props.title}</Text>
        <Chip label={`${refs().length}`} />
      </View>
      <If when={refs().length === 0}>
        <Text class="text-[12px] text-muted-foreground">{props.empty}</Text>
      </If>
      <Each of={refs()} key={(ref) => ref.path + ":" + ref.line + ":" + (ref.relation || "")}>
        {(ref) => (
          <View
            class={"flex-col gap-[1px] rounded-[7px] px-2 py-[5px] hover:bg-surface-2 " + COLOR_MOTION_CLASS}
            role="button"
            accessibilityLabel={t("common.viewFileLine", { path: ref().path, line: ref().line })}
            onPress={() => void props.s.openFileReview(ref().path, { line: ref().line })}
          >
            <View class="flex-row items-center gap-1.5" style={{ minWidth: 0 }}>
              <Text class="font-mono text-[11.5px] text-accent truncate flex-1">{ref().path}:{ref().line}</Text>
              <If when={!!props.showRelation && !!ref().relation}>
                <Chip label={ref().relation || ""} />
              </If>
            </View>
            <If when={!!ref().snippet}>
              <Text class="font-mono text-[11px] text-muted-foreground truncate">{ref().snippet || ""}</Text>
            </If>
          </View>
        )}
      </Each>
    </EntryView>
  );
}

/** Symbol detail tab: definition excerpt, same-file related symbols, references, tests and imports. */
export function ContextPanel(props: {
  s: Pick<GraphState, "selectRelatedSymbol"> & Pick<FilesState, "openFileReview">;
  item: () => GraphContextItem;
}) {
  const s = props.s;
  const item = () => props.item();
  const defLines = () => {
    const definition = item().definition || "";
    return definition ? definition.split("\n") : [];
  };
  const related = () => item().related_symbols || [];
  const symbolLines = () => {
    const start = item().symbol.line || 1;
    const end = item().symbol.end_line || start;
    return Math.max(1, end - start + 1);
  };
  const isExcerpt = () => defLines().length > 0 && defLines().length < symbolLines();
  const lineRange = () => `${item().symbol.line}${item().symbol.end_line ? `–${item().symbol.end_line}` : ""}`;
  return (
    <EntryView preset={DETAIL_IN} class="flex-col gap-3">
      <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
        <View class="flex-row items-center gap-2 border-b border-border bg-surface-2 px-3 py-2">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("graph.definition")}</Text>
          <Text class="text-[11px] text-faint">
            {t("common.lineRange", { range: lineRange() })}
            {isExcerpt() ? " · " + t("common.firstNLines", { n: defLines().length }) : ""}
          </Text>
          <View style={{ flex: 1 }} />
          <If when={!!item().truncated}>
            <Chip label={t("status.truncated")} tone="warning" />
          </If>
        </View>
        <If when={defLines().length === 0}>
          <Text class="text-[12px] text-muted-foreground px-3 py-2.5">{t("graph.noDefinitionExcerpt")}</Text>
        </If>
        <If when={defLines().length > 0}>
          <View class="flex-col gap-[1px] px-3 py-2">
            <Each of={defLines()} key="index">
              {(line, index) => (
                <View class="flex-row items-start gap-3">
                  <Text
                    class="font-mono text-[11px] text-faint"
                    style={{ width: 44, textAlign: "right", lineHeight: 17 }}
                  >
                    {(item().symbol.line || 1) + index()}
                  </Text>
                  <Text class="font-mono text-[11.5px] text-foreground flex-1" style={{ lineHeight: 17 }}>
                    {line() || " "}
                  </Text>
                </View>
              )}
            </Each>
          </View>
        </If>
      </View>

      <If when={related().length > 0}>
        <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-3">
          <View class="flex-row items-center gap-1.5">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("graph.otherFileSymbols")}</Text>
            <Chip label={`${related().length}`} />
            <Text class="text-[11px] text-faint">{t("action.clickToInspect")}</Text>
          </View>
          <View class="flex-row flex-wrap gap-1.5">
            <Each of={related()} key={(name) => name}>
              {(name) => (
                <Btn
                  variant="pill"
                  onPress={() => void s.selectRelatedSymbol(name())}
                  testID={"graph-related-" + name()}
                >
                  <Text class="font-mono text-[11.5px] text-foreground">{name()}</Text>
                </Btn>
              )}
            </Each>
          </View>
        </View>
      </If>

      <RefSection
        s={s}
        title={t("graph.consumersLabel")}
        empty={t("graph.noReferences")}
        refs={() => item().consumers || []}
        showRelation={true}
      />
      <RefSection s={s} title={t("graph.relatedTests")} empty={t("graph.noReferencingTests")} refs={() => item().tests || []} />
      <RefSection s={s} title={t("graph.importsLabel")} empty={t("graph.noImportersFound")} refs={() => item().dependencies || []} />
    </EntryView>
  );
}
