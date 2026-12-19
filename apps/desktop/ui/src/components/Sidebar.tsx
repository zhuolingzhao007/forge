import { Scroll, Text, View } from "nsh";
import { Badge, Button, Card, CardContent, CardDescription, CardHeader, CardTitle } from "nsh-shadcn";
import type { AppState } from "../store";

const NAV_ITEMS = [
  { id: "chat", label: "对话", glyph: "对" },
  { id: "runs", label: "运行", glyph: "运" },
  { id: "team", label: "团队", glyph: "团" },
  { id: "verify", label: "验证", glyph: "验" },
  { id: "knowledge", label: "知识", glyph: "知" },
];

export function Sidebar(props: { state: AppState }) {
  const s = props.state;
  return (
    <Card style={{ width: 250, flexShrink: 0, minHeight: 0 }} class="flex-col">
      <CardContent style={{ flex: 1, minHeight: 0, padding: 8 }} class="flex-col gap-2">
        <View class="flex-col gap-1">
          <Each of={NAV_ITEMS} key={(item) => item.id}>
            {(item) => (
              <View
                class={s.nav() === item().id
                  ? "flex-row items-center gap-2 rounded-md bg-accent px-2.5 py-1.5"
                  : "flex-row items-center gap-2 rounded-md px-2.5 py-1.5"}
                onPress={() => s.nav.set(item().id)}
              >
                <View class="items-center justify-center rounded bg-muted" style={{ width: 18, height: 18 }}>
                  <Text class="text-xs text-muted-foreground">{item().glyph}</Text>
                </View>
                <Text class={s.nav() === item().id ? "text-sm font-medium text-accent-foreground" : "text-sm text-foreground"}>
                  {item().label}
                </Text>
              </View>
            )}
          </Each>
        </View>
        <View class="flex-row items-center justify-between px-1">
          <Text class="text-xs font-semibold text-muted-foreground">最近运行</Text>
          <Badge label={String(s.runs().length)} variant="secondary" />
        </View>
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-1.5">
            <If when={s.runs().length === 0}>
              <Text class="text-xs text-muted-foreground p-2">还没有运行记录，发送一个任务开始使用。</Text>
            </If>
            <Each of={s.runs()} key={(r) => r.id}>
              {(run) => (
                <View
                  class={s.selectedRun() === run().id
                    ? "flex-col gap-1 rounded-md border border-primary bg-accent p-2.5"
                    : "flex-col gap-1 rounded-md border border-border bg-card p-2.5"}
                  onPress={() => void s.loadRun(run().id)}
                >
                  <Text class="text-xs font-medium text-foreground">{run().status} · {run().strategy}</Text>
                  <Text class="text-xs text-muted-foreground">{run().request.slice(0, 60)}</Text>
                </View>
              )}
            </Each>
          </View>
        </Scroll>
        <Button label="＋ 新任务" variant="outline" size="sm" onPress={() => s.newTask()} />
      </CardContent>
    </Card>
  );
}
