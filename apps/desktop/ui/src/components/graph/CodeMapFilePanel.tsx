import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { CodeMapNode, SymbolInfo } from "../../api/generated";
import { t } from "../../i18n";
import { Btn } from "../../ui/primitives";
import { CodeMapSection } from "./CodeMapSection";
import { CodeMapLinkRow } from "./CodeMapLinkRow";

/** File inspector panel: open file action and symbols defined in the selected file. */
export function CodeMapFilePanel(props: {
  node: CodeMapNode;
  symbols: SymbolInfo[];
  busy: boolean;
  onOpenFile: (path: string) => void;
  onSelectSymbol: (symbol: SymbolInfo) => void;
}) {
  return (
    <View class="flex-col gap-2.5">
      <View class="rounded-[10px] border border-border bg-background p-3 flex-col gap-1.5">
        <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 650 }}>{props.node.label}</Text>
        <Text class="font-mono text-[11px] text-muted-foreground">{props.node.path}</Text>
        <Btn variant="pill" onPress={() => props.onOpenFile(props.node.path)} testID="code-map-open-file">
          <Icon name="file" size={11} />
          <Text class="text-[11px] text-foreground">{t("action.viewFile")}</Text>
        </Btn>
      </View>

      <CodeMapSection title={t("graph.mapFileSymbolsTitle")} count={props.symbols.length}>
        <If when={props.busy}>
          <Text class="text-[11.5px] text-muted-foreground px-1 py-1">{t("graph.mapFileSymbolsLoading")}</Text>
        </If>
        <If when={!props.busy && props.symbols.length === 0}>
          <Text class="text-[11.5px] text-muted-foreground px-1 py-1">{t("graph.mapNoFileSymbols")}</Text>
        </If>
        <Each of={props.symbols} key={(sym) => sym.path + ":" + sym.line + ":" + sym.name}>
          {(sym, index) => (
            <CodeMapLinkRow
              label={sym().name}
              badge={sym().kind}
              testID={"code-map-file-symbol-" + index()}
              onPress={() => props.onSelectSymbol(sym())}
            />
          )}
        </Each>
      </CodeMapSection>
    </View>
  );
}
