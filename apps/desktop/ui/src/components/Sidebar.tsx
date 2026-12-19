import { Scroll, Text, View } from "nsh";
import { Badge, Button, Card, CardContent } from "nsh-shadcn";
import type { AppState } from "../store";

const NAV_ITEMS = [
  { id: "chat", label: "对话", icon: "message-square" },
  { id: "runs", label: "运行", icon: "terminal" },
  { id: "team", label: "团队", icon: "git-branch" },
  { id: "verify", label: "验证", icon: "circle-check" },
  { id: "knowledge", label: "知识", icon: "book-open" },
] as const;

export function Sidebar(props: { state: AppState }) {
  const s = props.state;
  return (
    <Card style={{ width: 248, flexShrink: 0, minHeight: 0 }} class="flex-col">
      <CardContent style={{ flex: 1, minHeight: 0, padding: 8 }} class="flex-col gap-2">
        <View class="flex-col gap-0.5">
          <Each of={NAV_ITEMS} key={(item) => item.id}>
            {(item) => (
              <Button
                label={item().label}
                icon={item().icon}
                variant={s.nav() === item().id ? "secondary" : "ghost"}
                size="sm"
                class="justify-start"
                onPress={() => s.nav.set(item().id)}
              />
            )}
          </Each>
        </View>

        <View class="flex-row items-center justify-between px-1 pt-1">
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
                  <View class="flex-row items-center gap-1.5">
                    <Badge label={run().status === "completed" ? "✓" : "·"} variant="secondary" />
                    <Text class="text-xs font-medium text-foreground">{run().strategy}</Text>
                  </View>
                  <Text class="text-xs text-foreground">{run().request.slice(0, 52)}</Text>
                </View>
              )}
            </Each>
          </View>
        </Scroll>

        <Button label="新任务" icon="plus" variant="outline" size="sm" class="justify-start" onPress={() => s.newTask()} />
      </CardContent>
    </Card>
  );
}
