import { EntryView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { Text, View } from "nsh";
import type { FilesState } from "../../state/files";
import type { GraphState } from "../../state/graph";
import type { GraphContextItem, GraphReference } from "../../types";
import { Btn, Chip } from "../../ui/primitives";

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
            class="flex-col gap-[1px] rounded-[7px] px-2 py-[5px] transition duration-150 hover:bg-surface-2"
            role="button"
            accessibilityLabel={`查看文件 ${ref().path} 第 ${ref().line} 行`}
            onPress={() => void props.s.openFileReview(ref().path)}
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
  return (
    <EntryView preset={DETAIL_IN} class="flex-col gap-3">
      <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
        <View class="flex-row items-center gap-2 border-b border-border bg-surface-2 px-3 py-2">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>定义</Text>
          <Text class="text-[11px] text-faint">
            第 {item().symbol.line}{item().symbol.end_line ? `–${item().symbol.end_line}` : ""} 行
            {isExcerpt() ? ` · 仅显示前 ${defLines().length} 行` : ""}
          </Text>
          <View style={{ flex: 1 }} />
          <If when={!!item().truncated}>
            <Chip label="已截断" tone="warning" />
          </If>
        </View>
        <If when={defLines().length === 0}>
          <Text class="text-[12px] text-muted-foreground px-3 py-2.5">没有可显示的定义片段。</Text>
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
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>同文件其他符号</Text>
            <Chip label={`${related().length}`} />
            <Text class="text-[11px] text-faint">点击继续查看</Text>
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
        title="消费者（按标识符推断的引用）"
        empty="未发现其他文件引用该符号。"
        refs={() => item().consumers || []}
        showRelation={true}
      />
      <RefSection s={s} title="相关测试" empty="未发现引用该符号的测试文件。" refs={() => item().tests || []} />
      <RefSection s={s} title="依赖导入" empty="未发现导入该文件的依赖。" refs={() => item().dependencies || []} />
    </EntryView>
  );
}
