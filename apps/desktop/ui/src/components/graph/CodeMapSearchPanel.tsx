import { Scroll, Text, View } from "nsh";
import type { CodeMapNode } from "../../api/generated";
import type { CodeSymbol } from "../../types";
import { filterLocalCodeMapNodes } from "../../lib/codeMapModel";
import { t } from "../../i18n";
import { CodeMapLinkRow } from "./CodeMapLinkRow";

/** Unified search dropdown: local module/file matches plus debounced symbol matches. */
export function CodeMapSearchPanel(props: {
  query: string;
  nodes: CodeMapNode[];
  symbols: CodeSymbol[];
  busy: boolean;
  onSelectNode: (id: string) => void;
  onSelectSymbol: (symbol: CodeSymbol) => void;
}) {
  const local = () => filterLocalCodeMapNodes(props.nodes, props.query);
  const syms = () => props.symbols.slice(0, 8);
  return (
    <If when={props.query.trim() !== ""}>
      <View
        testID="code-map-search-results"
        class="flex-col border-b border-border bg-surface px-3 py-2 shrink-0"
        style={{ flexShrink: 0 }}
      >
        <Scroll class="w-full" style={{ maxHeight: 220 }} contentStyle={{ width: "100%" }}>
          <View class="w-full flex-col gap-1">
        <Each of={local()} key={(node) => node.id}>
          {(node) => (
            <CodeMapLinkRow
              label={node().label}
              detail={node().path}
              testID={"code-map-search-node-" + node().id}
              onPress={() => props.onSelectNode(node().id)}
            />
          )}
        </Each>
        <Each of={syms()} key={(sym) => sym.path + ":" + sym.line + ":" + sym.name}>
          {(sym, index) => (
            <CodeMapLinkRow
              label={sym().name}
              detail={sym().path + ":" + sym().line}
              testID={"code-map-search-symbol-" + index()}
              onPress={() => props.onSelectSymbol(sym())}
            />
          )}
        </Each>
        <If when={local().length === 0 && syms().length === 0 && !props.busy}>
          <Text class="text-[11.5px] text-muted-foreground px-2 py-1">{t("graph.noMatchingSymbols")}</Text>
        </If>
          </View>
        </Scroll>
      </View>
    </If>
  );
}
