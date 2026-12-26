import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { FilesState } from "../../state/files";
import type { GraphState } from "../../state/graph";
import type { GraphContextItem } from "../../types";
import { Btn, Chip } from "../../ui/primitives";
import { ContextPanel } from "./ContextPanel";
import { ImpactPanel } from "./ImpactPanel";

export type GraphPanelState = GraphState & Pick<FilesState, "openFileReview">;

function freshnessLabel(freshness: string): string {
  return freshness === "current" ? "实时扫描" : freshness || "未知";
}

function EmptyGuide() {
  return (
    <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-4 py-4">
      <View class="flex-row items-center gap-2">
        <View class="text-accent">
          <Icon name="git-branch" size={15} />
        </View>
        <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>怎么使用代码图</Text>
      </View>
      <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 21 }}>
        1. 在左侧搜索符号名（如 GraphView、run_agent_background），或直接浏览项目符号列表。{"\n"}
        2. 点击符号查看定义、签名、消费者（引用）、相关测试与依赖导入。{"\n"}
        3. 点击文件路径可在应用内打开文件内容；点击「同文件其他符号」继续追踪。{"\n"}
        4. 切到「影响范围」查看修改该符号会波及哪些文件（按依赖距离）和测试。
      </Text>
      <Text class="text-[11.5px] text-faint" style={{ lineHeight: 18 }}>
        本地代码图按语法扫描当前项目源码；文件修改后重新搜索即可刷新。
      </Text>
    </View>
  );
}

/** Right-hand pane of the Code Graph page: selected symbol overview with detail / impact tabs. */
export function SymbolDetail(props: { s: GraphPanelState }) {
  const s = props.s;
  const ctx = () => s.graphContext()?.context || null;
  const item = () => (ctx()?.results || [])[0] || null;
  const tabClass = (tab: "context" | "impact") =>
    "text-[11.5px] " + (s.graphTab() === tab ? "text-primary-foreground" : "text-foreground");

  return (
    <View class="flex-col gap-3">
      <If when={item() !== null}>
        <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="flex-row items-center gap-2 flex-wrap">
            <Chip label={item()!.symbol.kind} />
            <Text class="font-mono text-[14px] text-foreground truncate" style={{ fontWeight: 650, flex: 1, minWidth: 0 }}>
              {item()!.symbol.name}
            </Text>
            <Chip
              label={freshnessLabel(item()!.freshness)}
              tone={item()!.freshness === "current" ? "success" : "warning"}
            />
            <Btn variant="pill" onPress={() => void s.openFileReview(item()!.symbol.path)} testID="graph-open-file">
              <Icon name="file" size={11} />
              <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>查看文件</Text>
            </Btn>
          </View>
          <Text class="font-mono text-[11.5px] text-muted-foreground truncate">
            {item()!.symbol.path}:{item()!.symbol.line}{item()!.symbol.end_line ? `–${item()!.symbol.end_line}` : ""}
          </Text>
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="font-mono text-[11.5px] text-foreground">{item()!.signature}</Text>
          </View>
          <View class="flex-row items-center gap-1.5">
            <Btn
              variant={s.graphTab() === "context" ? "primary" : "pill"}
              onPress={() => s.setGraphTab("context")}
              testID="graph-tab-context"
              style={{ height: 28 }}
            >
              <Text class={tabClass("context")} style={{ fontWeight: 550 }}>符号详情</Text>
            </Btn>
            <Btn
              variant={s.graphTab() === "impact" ? "primary" : "pill"}
              onPress={() => s.setGraphTab("impact")}
              testID="graph-tab-impact"
              style={{ height: 28 }}
            >
              <Text class={tabClass("impact")} style={{ fontWeight: 550 }}>影响范围</Text>
            </Btn>
            <View style={{ flex: 1 }} />
            <If when={s.graphBusy()}>
              <View class="animate-spin text-muted-foreground">
                <Icon name="loader-circle" size={12} />
              </View>
            </If>
          </View>
        </View>

        <If when={s.graphTab() === "context"}>
          <ContextPanel s={s} item={() => item() as GraphContextItem} />
        </If>
        <If when={s.graphTab() === "impact"}>
          <ImpactPanel s={s} item={() => item() as GraphContextItem} />
        </If>

        <View class="rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
            本地代码图通过语法扫描实时计算符号、引用、测试与依赖，用于快速判断改动影响面，不做编译器级语义解析。
          </Text>
        </View>
      </If>

      <If when={item() === null && s.graphBusy()}>
        <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="animate-spin text-accent">
            <Icon name="loader-circle" size={13} />
          </View>
          <Text class="text-[12px] text-muted-foreground">正在查询符号…</Text>
        </View>
      </If>

      <If when={item() === null && !s.graphBusy() && ctx() !== null}>
        <View class="flex-col gap-1.5 rounded-[10px] border border-warning bg-warning-weak px-3.5 py-3">
          <Text class="text-[12.5px] text-warning" style={{ fontWeight: 600 }}>未找到符号</Text>
          <Text class="text-[12px] text-warning">
            {(ctx()?.symbols_not_found || []).join(", ") || "请检查拼写，或从左侧列表选择。"}
          </Text>
        </View>
      </If>

      <If when={item() === null && !s.graphBusy() && ctx() === null}>
        <EmptyGuide />
      </If>
    </View>
  );
}
