import { Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Btn, Chip, FormSelect, inputClass } from "../ui/primitives";

export function GraphView(props: { state: AppState }) {
  const s = props.state;
  const ctx = () => s.graphContext()?.context || null;
  return (
    <PageView>
      <PageHeader title="代码图" sub="符号 · 消费者 · 测试影响" />
      <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4 py-2.5" style={{ flexShrink: 0 }}>
        <Input
          value={s.graphSymbols()}
          onChange={(e) => s.graphSymbols.set(e.value)}
          placeholder="输入符号名，例如 OrdersSheet, startGame"
          accessibilityLabel="符号名"
          testID="graph-symbols"
          class={inputClass}
          style={{ height: 34, flex: 1 }}
        />
        <View style={{ width: 110 }}>
          <FormSelect
            value={s.graphDepth()}
            items={[
              { value: "1", title: "深度 1" },
              { value: "2", title: "深度 2" },
              { value: "3", title: "深度 3" },
            ]}
            onChange={(v) => s.graphDepth.set(v)}
            accessibilityLabel="上下文深度"
          />
        </View>
        <Btn variant="primary" disabled={s.graphBusy()} onPress={() => void s.runGraphContext()} testID="graph-query">
          <Icon name="search" size={13} />
          <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
            {s.graphBusy() ? "查询中…" : "查询"}
          </Text>
        </Btn>
      </View>
      <PageScroll maxWidth={900} gap={12}>
        <If when={!ctx()}>
          <View class="flex-col items-center gap-2 pt-10 px-4">
            <View class="text-faint">
              <Icon name="search" size={28} />
            </View>
            <Text class="text-[13px] text-muted-foreground text-center" style={{ lineHeight: 21 }}>
              选择一个项目，输入一个或多个符号名（逗号或空格分隔），查看定义、消费者、相关测试与新鲜度。
            </Text>
          </View>
        </If>
        <If when={!!ctx()}>
          <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
            <View class="flex-row items-center gap-2">
              <Chip label={ctx()!.metadata.freshness} tone={ctx()!.metadata.freshness === "current" ? "success" : "warning"} />
              <Text class="text-[12px] text-muted-foreground">providers: {(ctx()!.metadata.providers || []).join(", ")}</Text>
              <If when={ctx()!.truncated}><Chip label="truncated" tone="warning" /></If>
            </View>
            <Each of={ctx()!.metadata.incomplete_reasons || []} key="index">
              {(reason) => <Text class="text-[11.5px] text-faint">· {reason()}</Text>}
            </Each>
            <If when={(ctx()!.symbols_not_found || []).length > 0}>
              <Text class="text-[12px] text-warning">未找到: {(ctx()!.symbols_not_found || []).join(", ")}</Text>
            </If>
          </View>
          <Each of={ctx()!.results || []} key={(item) => item.symbol.path + ":" + item.symbol.line + ":" + item.symbol.name}>
            {(result) => (
              <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
                <View class="flex-row items-center gap-2">
                  <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{result().symbol.name}</Text>
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                    {result().symbol.path}:{result().symbol.line}
                  </Text>
                  <Chip label={result().freshness} tone={result().freshness === "current" ? "success" : "warning"} />
                </View>
                <Text class="text-[12px] text-muted-foreground" style={{ fontFamily: "Menlo" }}>{result().signature}</Text>
                <View class="flex-col gap-1">
                  <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                    消费者 ({ (result().consumers || []).length })
                  </Text>
                  <Each of={result().consumers || []} key={(c) => c.path + ":" + c.line}>
                    {(ref) => (
                      <Text class="text-[12px] text-muted-foreground truncate">· {ref().path}:{ref().line} {ref().snippet || ""}</Text>
                    )}
                  </Each>
                </View>
                <View class="flex-col gap-1">
                  <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 10.5, fontWeight: 650 }}>
                    相关测试 ({ (result().tests || []).length })
                  </Text>
                  <Each of={result().tests || []} key={(t) => t.path + ":" + t.line}>
                    {(ref) => (
                      <Text class="text-[12px] text-muted-foreground truncate">· {ref().path}:{ref().line}</Text>
                    )}
                  </Each>
                </View>
              </View>
            )}
          </Each>
        </If>
      </PageScroll>
    </PageView>
  );
}
