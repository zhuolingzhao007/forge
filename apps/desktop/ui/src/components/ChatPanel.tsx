import { Scroll, Text, View } from "nsh";
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Textarea,
} from "nsh-shadcn";
import type { AppState } from "../store";

export function ChatPanel(props: { state: AppState }) {
  const s = props.state;
  return (
    <Card style={{ flex: 1, minWidth: 0, minHeight: 0 }} class="flex-col">
      <CardHeader>
        <View class="flex-row items-center gap-2">
          <CardTitle title="任务对话" />
          <Badge label={s.busy() ? "执行中" : s.selectedRun() ? "查看历史" : "就绪"} variant={s.busy() ? "default" : "secondary"} />
        </View>
        <CardDescription description={s.liveStatus()} />
      </CardHeader>
      <CardContent style={{ flex: 1, minHeight: 0, padding: 12 }} class="flex-col gap-3">
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-3 p-1">
            <If when={s.transcript() === "" && s.currentPrompt() === "" && !s.busy()}>
              <View class="flex-col items-center gap-2 p-8">
                <Text class="text-lg font-semibold text-foreground">今天想让 Forge 做什么？</Text>
                <Text class="text-sm text-muted-foreground">选择项目，描述任务。Forge 会阅读代码、修改文件、运行验证，并展示每一步。</Text>
              </View>
            </If>
            <If when={s.currentPrompt() !== ""}>
              <View class="flex-row gap-2">
                <View class="items-center justify-center rounded-md bg-muted" style={{ width: 24, height: 24, flexShrink: 0 }}>
                  <Text class="text-xs font-semibold text-muted-foreground">你</Text>
                </View>
                <View class="rounded-lg border border-border bg-background px-3 py-2" style={{ maxWidth: "85%" }}>
                  <Text class="text-sm text-foreground">{s.currentPrompt()}</Text>
                </View>
              </View>
            </If>
            <If when={s.transcript() !== "" || s.busy()}>
              <View class="flex-row gap-2">
                <View class="items-center justify-center rounded-md bg-primary" style={{ width: 24, height: 24, flexShrink: 0 }}>
                  <Text class="text-xs font-semibold text-primary-foreground">F</Text>
                </View>
                <View class="flex-1 flex-col gap-1.5">
                  <Text class="text-xs text-muted-foreground">Forge Agent</Text>
                  <View class="rounded-lg border border-border bg-card p-3">
                    <If when={s.transcript() === ""}>
                      <Text class="text-sm text-muted-foreground">正在理解任务并检查项目…</Text>
                    </If>
                    <Each of={s.transcript().split("\n")} key="index">
                      {(line) => (
                        <If when={line() !== ""}>
                          <Text class={line().indexOf("· ") === 0 ? "text-xs text-muted-foreground" : "text-sm text-foreground"}>
                            {line()}
                          </Text>
                        </If>
                      )}
                    </Each>
                  </View>
                </View>
              </View>
            </If>
          </View>
        </Scroll>

        <View class="rounded-xl border border-border bg-background p-2 flex-col gap-2">
          <Textarea
            value={s.draft()}
            onChange={(e) => s.draft.set(e.value)}
            onSubmit={() => void s.send()}
            placeholder="描述你要完成的任务… 例如：修复登录后状态丢失的问题"
            accessibilityLabel="任务描述"
            style={{ minHeight: 44 }}
          />
          <View class="flex-row items-center gap-2">
            <Badge label="项目内自动允许写入" variant="secondary" />
            <View class="flex-1" />
            <If when={s.busy()} else={<Button label="发送" icon="send" onPress={() => void s.send()} size="sm" />}>
              <Button label="停止" variant="destructive" onPress={() => void s.cancel()} size="sm" />
            </If>
          </View>
        </View>
      </CardContent>
    </Card>
  );
}
