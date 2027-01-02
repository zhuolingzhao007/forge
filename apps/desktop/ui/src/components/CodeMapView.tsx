import { Text, View, signal } from "nsh";
import { Icon } from "ui-native";
import type { CodeMapNode } from "../api/generated";
import type { NavPage } from "../state/core";
import type { AppState } from "../store";
import { fileMention } from "../lib/mentions";
import { codeMapCardSummary } from "../lib/codeMapModel";
import { t } from "../i18n";
import { NoticeBar, PageView } from "../ui/page";
import { Btn, Chip } from "../ui/primitives";
import { Input } from "../ui/input";
import { graphFreshnessLabel } from "../ui/format";
import type { GraphPanelState } from "./graph/SymbolDetail";
import { CodeMapBoard } from "./graph/CodeMapBoard";
import { CodeMapInspector } from "./graph/CodeMapInspector";
import { CodeMapSearchPanel } from "./graph/CodeMapSearchPanel";

export type CodeMapViewState = GraphPanelState
  & Pick<AppState, "project" | "notice" | "draft" | "updateDraft">
  & { selectNav: (id: NavPage) => void };

/** Code Map page shell: header, unified search, map board and right-hand inspector. */
export function CodeMapView(props: { state: CodeMapViewState }) {
  const s = props.state;
  const focusRequest = signal<{ id: string; seq: number } | null>(null);

  const discussNode = (node: CodeMapNode) => {
    const files = node.kind === "file" ? [node.path] : node.top_files.slice(0, 3);
    const mentions = files.map((f) => "@" + fileMention(f)).join(" ");
    s.updateDraft((draft) => (mentions ? mentions + " " : "") + draft);
    s.selectNav("chat");
  };

  const onSearchSelectNode = (id: string) => {
    s.selectCodeMapNode(id);
    s.setCodeMapQuery("");
    focusRequest.set({ id, seq: (focusRequest()?.seq ?? 0) + 1 });
  };

  return (
    <PageView>
      <View class="flex-col gap-2 border-b border-border bg-surface px-4 py-2.5" style={{ flexShrink: 0 }}>
        <View class="flex-row items-center gap-2 min-w-0">
          <Text class="text-sm text-foreground font-semibold shrink-0">{t("graph.mapTitle")}</Text>
          <Text class="text-xs text-muted-foreground flex-1 min-w-0 truncate">{t("graph.mapSubtitle")}</Text>
          <View class="flex-row items-center gap-2 shrink-0">
            <If when={s.codeMap() !== null}>
              <Chip label={t("common.revLabel", { rev: s.codeMap()?.metadata.graph_revision ?? 0 })} />
              <Chip label={graphFreshnessLabel(s.codeMap()?.metadata.freshness ?? "unknown")} />
            </If>
            <Btn
              variant="pill"
              disabled={s.aiSummaryBusy() || !s.project() || !s.codeMap()}
              onPress={() => void s.requestCodeMapAiSummaries()}
              testID="code-map-ai-summary"
            >
              <Icon name="sparkles" size={11} />
              <Text class="text-xs text-foreground font-medium">
                {s.aiSummaryBusy() ? t("graph.mapAiSummarizing") : t("graph.mapAiSummary")}
              </Text>
            </Btn>
            <Btn
              variant="pill"
              disabled={!s.project()}
              onPress={() => void s.reloadCodeMap()}
              testID="code-map-refresh"
            >
              <Icon name="refresh-cw" size={11} />
              <Text class="text-xs text-foreground font-medium">{t("graph.mapRefresh")}</Text>
            </Btn>
          </View>
        </View>

        <View class="flex-row items-center gap-2" style={{ minWidth: 0 }}>
          <If when={s.codeMapScope() !== ""}>
            <Btn variant="pill" onPress={() => void s.setCodeMapScope("")} testID="code-map-breadcrumb-root">
              <Text class="text-[11.5px] text-foreground">{t("graph.mapBreadcrumbRoot")}</Text>
            </Btn>
            <View class="text-faint">
              <Icon name="chevron-right" size={12} />
            </View>
            <Text class="font-mono text-[11.5px] text-foreground truncate flex-1">{s.codeMapScope()}</Text>
          </If>
          <If when={s.codeMapScope() === ""}>
            <Text class="text-[11.5px] text-muted-foreground flex-1">{t("graph.mapBreadcrumbRoot")}</Text>
          </If>
          <Input
            value={s.codeMapQuery()}
            onChange={(e) => s.setCodeMapQuery(e.value)}
            placeholder={t("graph.mapSearchPlaceholder")}
            accessibilityLabel={t("graph.mapSearchLabel")}
            testID="graph-search"
            style={{ width: 260, height: 30, flexShrink: 0 }}
          />
        </View>
      </View>

      <NoticeBar message={() => s.notice()} />

      <CodeMapSearchPanel
        query={s.codeMapQuery()}
        nodes={s.codeMap()?.nodes ?? []}
        symbols={s.codeMapSearchResults()}
        busy={s.codeMapSearchBusy()}
        onSelectNode={onSearchSelectNode}
        onSelectSymbol={(sym) => void s.openCodeMapSymbol(sym)}
      />

      <View class="flex-1 flex-row" style={{ minWidth: 0, minHeight: 0 }}>
        <CodeMapBoard
          map={s.codeMap()}
          busy={s.codeMapBusy()}
          hasProject={s.project() !== null}
          selectedId={s.codeMapSelectedId()}
          focusRequest={focusRequest()}
          summaryFor={(node) => codeMapCardSummary(node, s.aiSummaries(), s.codeMap()?.metadata.graph_revision)}
          onSelect={(id) => s.selectCodeMapNode(id)}
          onDrill={(path) => void s.setCodeMapScope(path)}
        />
        <CodeMapInspector
          s={s}
          onDiscuss={discussNode}
        />
      </View>
    </PageView>
  );
}
