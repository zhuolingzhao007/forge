import { mount, Scroll, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import {
  Badge,
  Button,
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Field,
  FieldLabel,
  Input,
  Select,
  Textarea,
} from "nsh-shadcn";
import { ForgeApi } from "ui-native";

type Project = { id: string; name: string; root: string };
type RunRow = {
  id: string;
  project: string;
  status: string;
  strategy: string;
  request: string;
  createdAt: number;
};
type Model = { provider: string; id: string };
type Live = { running: boolean; status: string; transcript: string };
type EventItem = { seq: number; type: string; createdAt: number };
type FileItem = { path: string; tool: string };
type Report = {
  wall_time_ms: number;
  span_count: number;
  tool_calls: number;
  failed_tool_calls: number;
  files_changed: number;
  duplicate_file_reads: number;
  edit_conflicts: number;
  verification_outcomes: string[];
};

async function api(route: string, body: unknown = {}): Promise<any> {
  const raw = await ForgeApi.request(route, JSON.stringify(body));
  return JSON.parse(raw);
}

function App() {
  const projects = signal<Project[]>([]);
  const runs = signal<RunRow[]>([]);
  const models = signal<Model[]>([]);
  const project = signal<Project | null>(null);
  const model = signal("auto");
  const draft = signal("");
  const busy = signal(false);
  const currentRun = signal<string | null>(null);
  const selectedRun = signal<string | null>(null);
  const transcript = signal("");
  const liveStatus = signal("选择项目，输入任务，发送即可开始");
  const events = signal<EventItem[]>([]);
  const files = signal<FileItem[]>([]);
  const report = signal<Report | null>(null);
  const runMeta = signal<{ status: string; strategy: string } | null>(null);
  const settingsOpen = signal(false);
  const dataDir = signal("");

  const refreshBootstrap = async () => {
    try {
      const data = await api("/bootstrap");
      projects.set(data.projects);
      runs.set(data.runs);
      models.set(data.models);
      dataDir.set(data.dataDir);
      if (!project() && data.projects.length > 0) {
        project.set(data.projects[0]);
      }
      const live = data.live || {};
      const rid = currentRun();
      if (rid && live[rid]) {
        transcript.set(live[rid].transcript || "");
        liveStatus.set(live[rid].status || "");
        if (busy() && !live[rid].running) {
          busy.set(false);
          await loadRun(rid);
        }
      }
    } catch (err) {
      liveStatus.set("连接后端失败: " + String(err));
    }
  };

  const loadRun = async (runId: string) => {
    selectedRun.set(runId);
    try {
      const data = await api("/events", { run_id: runId });
      events.set(data.events || []);
      files.set(data.files || []);
      report.set(data.report || null);
      runMeta.set(data.run || null);
      const live = (await api("/live")).runs || {};
      if (live[runId]) {
        transcript.set(live[runId].transcript || "");
        liveStatus.set(live[runId].status || "");
      } else {
        liveStatus.set(data.run ? `历史运行 · ${data.run.status}` : "");
      }
    } catch (err) {
      liveStatus.set("读取运行失败: " + String(err));
    }
  };

  const openProject = async () => {
    try {
      const picked = await api("/pick_project");
      if (!picked.path) return;
      const p = await api("/open_project", { path: picked.path });
      project.set(p);
      liveStatus.set(`已打开项目 ${p.name}`);
      await refreshBootstrap();
      project.set(p);
    } catch (err) {
      liveStatus.set("打开项目失败: " + String(err));
    }
  };

  const send = async () => {
    const prompt = draft().trim();
    if (!prompt || busy()) return;
    const p = project();
    if (!p) {
      liveStatus.set("请先点击「选择项目」");
      return;
    }
    let modelSpec: { provider: string; id: string } | null = null;
    const mv = model();
    if (mv && mv !== "auto") {
      const idx = mv.indexOf("::");
      if (idx > 0) modelSpec = { provider: mv.slice(0, idx), id: mv.slice(idx + 2) };
    }
    draft.set("");
    busy.set(true);
    transcript.set("");
    events.set([]);
    files.set([]);
    report.set(null);
    liveStatus.set("正在启动 Agent…");
    try {
      const res = await api("/run", { workspace: p.root, prompt, model: modelSpec });
      currentRun.set(res.runId);
      selectedRun.set(res.runId);
    } catch (err) {
      busy.set(false);
      liveStatus.set("启动失败: " + String(err));
    }
  };

  void refreshBootstrap();
  setInterval(() => {
    void (async () => {
      try {
        const live = (await api("/live")).runs || {};
        const rid = currentRun();
        if (rid && live[rid]) {
          transcript.set(live[rid].transcript || "");
          liveStatus.set(live[rid].status || "");
          if (busy() && !live[rid].running) {
            busy.set(false);
            await loadRun(rid);
            await refreshBootstrap();
            const rid2 = currentRun();
            if (rid2) await loadRun(rid2);
          }
        }
      } catch {
        // backend temporarily unavailable while starting
      }
    })();
  }, 700);

  const modelItems = () => [
    { value: "auto", title: "Auto · 首个可用模型" },
    ...models().map((m) => ({ value: `${m.provider}::${m.id}`, title: `${m.provider} / ${m.id}` })),
  ];

  return (
    <View class="flex-1 flex-col bg-background text-foreground" style={{ height: "100%", minHeight: 0 }}>
      {/* Top bar */}
      <View class="flex-row items-center gap-2 border-b border-border bg-card px-3" style={{ height: 48, flexShrink: 0 }}>
        <Text class="text-base font-semibold text-foreground">Forge</Text>
        <Button
          label={project() ? project()!.name : "选择项目"}
          variant="outline"
          size="sm"
          onPress={openProject}
        />
        <View style={{ width: 240 }}>
          <Select
            items={modelItems()}
            value={model()}
            onValueChange={(e) => model.set(e.value || "auto")}
            placeholder="选择模型"
          />
        </View>
        <View class="flex-1" />
        <Badge label={busy() ? "运行中" : "Runtime 就绪"} variant={busy() ? "default" : "secondary"} />
        <Button label="设置" variant="ghost" size="sm" onPress={() => settingsOpen.set(true)} />
      </View>

      {/* Body */}
      <View class="flex-1 flex-row gap-2.5 p-2.5" style={{ minHeight: 0 }}>
        {/* Sidebar */}
        <Card style={{ width: 250, flexShrink: 0, minHeight: 0 }}>
          <CardHeader>
            <CardTitle title="运行记录" />
            <CardDescription description={`${runs().length} 条历史运行`} />
          </CardHeader>
          <CardContent style={{ flex: 1, minHeight: 0, padding: 8 }}>
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col gap-1.5">
                <If when={runs().length === 0}>
                  <Text class="text-xs text-muted-foreground p-2">还没有运行记录，发送一个任务开始使用。</Text>
                </If>
                <Each of={runs()} key={(r) => r.id}>
                  {(run) => (
                    <View
                      class={selectedRun() === run().id
                        ? "flex-col gap-1 rounded-md border border-primary bg-accent p-2.5"
                        : "flex-col gap-1 rounded-md border border-border bg-card p-2.5"}
                      onPress={() => void loadRun(run().id)}
                    >
                      <View class="flex-row items-center gap-2">
                        <Text class="text-xs font-medium text-foreground">{run().status} · {run().strategy}</Text>
                      </View>
                      <Text class="text-xs text-muted-foreground">{run().request.slice(0, 60)}</Text>
                    </View>
                  )}
                </Each>
              </View>
            </Scroll>
          </CardContent>
        </Card>

        {/* Center */}
        <Card style={{ flex: 1, minWidth: 0, minHeight: 0 }} class="flex-col">
          <CardHeader>
            <View class="flex-row items-center gap-2">
              <CardTitle title="任务对话" />
              <Badge label={busy() ? "执行中" : "就绪"} variant={busy() ? "default" : "secondary"} />
            </View>
            <CardDescription description={liveStatus()} />
          </CardHeader>
          <CardContent style={{ flex: 1, minHeight: 0, padding: 12 }} class="flex-col gap-3">
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col gap-3 p-1">
                <If when={transcript() === "" && !busy()}>
                  <View class="flex-col items-center gap-2 p-6">
                    <Text class="text-lg font-semibold text-foreground">今天想让 Forge 做什么？</Text>
                    <Text class="text-sm text-muted-foreground">选择项目，描述任务。Forge 会阅读代码、修改文件、运行验证，并展示每一步。</Text>
                  </View>
                </If>
                <If when={transcript() !== "" || busy()}>
                  <View class="flex-col gap-2">
                    <View class="flex-row gap-2">
                      <Badge label="Forge Agent" variant="secondary" />
                    </View>
                    <View class="rounded-lg border border-border bg-background p-3">
                      <View class="flex-col">
                        <Each of={(transcript() || "正在理解任务并检查项目…").split("\n")} key="index">
                          {(line) => <Text class="text-sm text-foreground">{line()}</Text>}
                        </Each>
                      </View>
                    </View>
                  </View>
                </If>
              </View>
            </Scroll>

            {/* Composer */}
            <View class="rounded-xl border border-border bg-background p-2 flex-col gap-2">
              <Textarea
                value={draft()}
                onChange={(e) => draft.set(e.value)}
                onSubmit={() => void send()}
                placeholder="描述你要完成的任务… 例如：修复登录后状态丢失的问题"
                style={{ minHeight: 44 }}
              />
              <View class="flex-row items-center gap-2">
                <Badge label="项目内自动允许写入" variant="secondary" />
                <View class="flex-1" />
                <Button
                  label={busy() ? "运行中…" : "发送"}
                  onPress={() => void send()}
                  disabled={busy()}
                  size="sm"
                />
              </View>
            </View>
          </CardContent>
        </Card>

        {/* Inspector */}
        <Card style={{ width: 320, flexShrink: 0, minHeight: 0 }} class="flex-col">
          <CardHeader>
            <View class="flex-row items-center gap-2">
              <CardTitle title="运行检查器" />
              <Badge label={runMeta()?.status || (busy() ? "运行中" : "空闲")} variant="secondary" />
            </View>
            <CardDescription description={selectedRun() ? `Run ${selectedRun()!.slice(0, 8)}` : "尚未选择运行"} />
          </CardHeader>
          <CardContent style={{ flex: 1, minHeight: 0, padding: 12 }} class="flex-col gap-3">
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col gap-3">
                <View class="flex-col gap-1.5">
                  <Text class="text-xs font-semibold text-muted-foreground">修改文件</Text>
                  <If when={files().length === 0}>
                    <Text class="text-xs text-muted-foreground">暂无修改</Text>
                  </If>
                  <Each of={files()} key={(f) => f.path}>
                    {(f) => (
                      <View class="flex-row items-center gap-2">
                        <Badge label={f().tool === "write_file" ? "A" : "M"} variant="secondary" />
                        <Text class="text-xs text-foreground">{f().path}</Text>
                      </View>
                    )}
                  </Each>
                </View>

                <View class="flex-col gap-1.5">
                  <Text class="text-xs font-semibold text-muted-foreground">度量与成本</Text>
                  <View class="flex-row gap-2">
                    <View class="flex-1 rounded-md border border-border bg-background p-2">
                      <Text class="text-sm font-semibold text-foreground">{report() ? `${report()!.wall_time_ms}ms` : "—"}</Text>
                      <Text class="text-xs text-muted-foreground">实际耗时</Text>
                    </View>
                    <View class="flex-1 rounded-md border border-border bg-background p-2">
                      <Text class="text-sm font-semibold text-foreground">{report() ? `${report()!.tool_calls}` : "—"}</Text>
                      <Text class="text-xs text-muted-foreground">工具调用</Text>
                    </View>
                  </View>
                  <View class="flex-row gap-2">
                    <View class="flex-1 rounded-md border border-border bg-background p-2">
                      <Text class="text-sm font-semibold text-foreground">{report() ? `${report()!.span_count}` : "—"}</Text>
                      <Text class="text-xs text-muted-foreground">Spans</Text>
                    </View>
                    <View class="flex-1 rounded-md border border-border bg-background p-2">
                      <Text class="text-sm font-semibold text-foreground">{report() ? `${report()!.files_changed}` : "—"}</Text>
                      <Text class="text-xs text-muted-foreground">修改文件</Text>
                    </View>
                  </View>
                </View>

                <View class="flex-col gap-1.5">
                  <Text class="text-xs font-semibold text-muted-foreground">验证</Text>
                  <If when={!report() || report()!.verification_outcomes.length === 0}>
                    <Text class="text-xs text-muted-foreground">暂无验证结果</Text>
                  </If>
                  <Each of={report()?.verification_outcomes || []} key="index">
                    {(item) => <Badge label={item()} variant="secondary" />}
                  </Each>
                </View>

                <View class="flex-col gap-1.5">
                  <Text class="text-xs font-semibold text-muted-foreground">事件</Text>
                  <Each of={events()} key={(e) => String(e.seq)}>
                    {(e) => (
                      <Text class="text-xs text-muted-foreground">#{e().seq} {e().type}</Text>
                    )}
                  </Each>
                </View>
              </View>
            </Scroll>
          </CardContent>
        </Card>
      </View>

      {/* Settings */}
      <Dialog open={settingsOpen()} onOpenChange={(e) => settingsOpen.set(e.open)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle text="设置" />
            <DialogDescription text="模型与凭据沿用 Pi 配置（~/.pi/agent/models.json、auth.json）。" />
          </DialogHeader>
          <View class="flex-col gap-3">
            <Field>
              <FieldLabel label="数据目录" />
              <Input value={dataDir()} readonly />
            </Field>
            <Field>
              <FieldLabel label="已配置模型数" />
              <Input value={String(models().length)} readonly />
            </Field>
            <Field>
              <FieldLabel label="审批策略" />
              <Input value="项目内写入自动允许（ToolGateway 仍限制路径越界与哈希冲突）" readonly />
            </Field>
          </View>
          <DialogFooter>
            <Button label="关闭" variant="outline" onPress={() => settingsOpen.set(false)} />
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </View>
  );
}

mount(() => (
  <Window id="main">
    <App />
  </Window>
));
