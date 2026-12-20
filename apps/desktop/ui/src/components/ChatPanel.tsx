import { effect, Scroll, signal, Text, View } from "nsh";
import type { InputRef, ScrollRef } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { ChatTurn, LiveRun, LiveTool, UiTool, PendingApproval, VerificationItem, FileItem, RunPlan } from "../types";
import { formatDuration, statusLabel, statusTone, toolIcon } from "../ui/format";
import { Btn, Chip, IconBtn } from "../ui/primitives";
import { DiffCard, VerificationCard } from "../ui/cards";
import { AttachmentChip, PendingAttachmentTile } from "../ui/attachments";

const SUGGESTIONS = [
  { label: "修复一个 Bug", prompt: "修复一个 Bug：" },
  { label: "增加一个功能", prompt: "增加一个功能：" },
  { label: "重构某个模块", prompt: "重构某个模块：" },
  { label: "解释这段代码", prompt: "解释这段代码：" },
];

type ToolView = UiTool;

function toUiTool(t: LiveTool, i: number): UiTool {
  return {
    key: t.id || t.name + "-" + i,
    name: t.name,
    arg: t.arg,
    state: t.state,
    durationMs: t.durationMs,
    output: "",
    diff: "",
    error: "",
  };
}

function outputPreview(tool: ToolView): string {
  const text = tool.error ? tool.error : tool.output;
  if (!text) return "";
  const lines = text.split("\n");
  if (lines.length <= 16) return text;
  return lines.slice(0, 16).join("\n") + `\n… 其余 ${lines.length - 16} 行`;
}

function ToolRow(props: { tool: () => ToolView; expanded: () => boolean; onToggle: () => void }) {
  const stateCls = () => {
    if (props.tool().state === "failed") return "text-danger";
    if (props.tool().state === "running") return "text-muted-foreground";
    return "text-success";
  };
  return (
    <View class="flex-col my-2 rounded-[8px] border border-border bg-surface overflow-hidden">
      <View
        class="flex-row items-center gap-2 px-[10px] py-[7px] transition duration-150 hover:bg-surface-2"
        role="button"
        accessibilityLabel={props.tool().name}
        onPress={() => props.onToggle()}
      >
        <View class="text-muted-foreground">
          <Icon name={toolIcon(props.tool().name)} size={14} />
        </View>
        <Text class="text-[12px] text-foreground font-mono" style={{ fontWeight: 550 }}>
          {props.tool().name}
        </Text>
        <Text class="flex-1 text-[12px] text-muted-foreground font-mono truncate">
          {props.tool().arg}
        </Text>
        <View class="flex-row items-center gap-1">
          <If when={props.tool().state === "running"}>
            <View class="animate-spin text-muted-foreground">
              <Icon name="loader-circle" size={11} />
            </View>
            <Text class="text-[11px] text-muted-foreground">执行中</Text>
          </If>
          <If when={props.tool().state === "done"}>
            <View class="text-success">
              <Icon name="check" size={11} />
            </View>
            <Text class="text-[11px] text-success">
              {props.tool().durationMs > 0 ? formatDuration(props.tool().durationMs) : "完成"}
            </Text>
          </If>
          <If when={props.tool().state === "failed"}>
            <View class="text-danger">
              <Icon name="circle-alert" size={11} />
            </View>
            <Text class="text-[11px] text-danger">失败</Text>
          </If>
        </View>
      </View>
      <If when={props.expanded()}>
        <View class="border-t border-border bg-surface-2 px-3 py-2">
          <Text class="font-mono text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {outputPreview(props.tool()) || "（展开后没有更多输出）"}
          </Text>
        </View>
      </If>
    </View>
  );
}

function PlanCard(props: { plan: () => RunPlan; onRunTeam: () => void }) {
  const tasks = () => (props.plan().plan?.tasks || []);
  const objective = () => props.plan().plan?.objective || "";
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-accent">
          <Icon name="list" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>执行计划</Text>
        <Chip label={`Team · ${tasks().length} 个任务`} tone="accent" />
        <View class="flex-1" />
        <Btn variant="primary" onPress={() => props.onRunTeam()} testID="plan-run-team">
          <Icon name="play" size={11} />
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>以团队执行</Text>
        </Btn>
      </View>
      <View class="flex-col gap-[3px] px-3 py-2.5">
        <If when={objective() !== ""}>
          <Text class="text-[12px] text-muted-foreground pb-1">{objective()}</Text>
        </If>
        <Each of={tasks()} key={(t, i) => (t.localId || "task") + ":" + i}>
          {(task, index) => (
            <View class="flex-row items-center gap-2 py-[2px]">
              <Text class="text-[12px] text-muted-foreground flex-1 truncate">
                {index() + 1}. {task().objective}
              </Text>
              <Text class="text-[11px] text-faint">
                {(task().dependsOn || []).length > 0 ? `depends on ${(task().dependsOn || []).join(", ")}` : task().localId || ""}
              </Text>
            </View>
          )}
        </Each>
        <If when={tasks().length === 0}>
          <Text class="text-[12px] text-muted-foreground">计划里没有任务</Text>
        </If>
      </View>
    </View>
  );
}

function ApprovalCard(props: { pending: () => PendingApproval; onDecide: (id: string, allow: boolean) => void }) {
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3 py-[9px]">
        <View class="text-warning">
          <Icon name="shield-check" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>需要审批</Text>
        <Chip label="等待确认" tone="warning" />
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[12.5px] text-foreground">{props.pending().summary}</Text>
        <If when={props.pending().path !== ""}>
          <Text class="font-mono text-[11.5px] text-muted-foreground">{props.pending().path}</Text>
        </If>
        <View class="flex-row items-center gap-2 pt-1">
          <Btn variant="primary" onPress={() => props.onDecide(props.pending().id, true)} testID="approve-allow">
            <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>批准并运行</Text>
          </Btn>
          <Btn onPress={() => props.onDecide(props.pending().id, false)} testID="approve-deny">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>拒绝</Text>
          </Btn>
        </View>
      </View>
    </View>
  );
}

function AgentMessage(props: {
  s: AppState;
  turn: () => ChatTurn;
  text: () => string;
  tools: () => ToolView[];
  running: () => boolean;
  error: () => string | null;
  diffs: () => string[];
  files: () => FileItem[];
  verification: () => VerificationItem | null;
  plan: () => RunPlan | null;
  pending: () => PendingApproval | null;
  turnKey: string;
}) {
  const s = props.s;
  const isExpanded = (key: string) => !!s.expandedTools()[key];
  const toggleTool = (key: string) => {
    s.expandedTools.update((m) => ({ ...m, [key]: !m[key] }));
  };
  const prompt = () => props.turn().prompt;
  return (
    <View class="flex-row gap-[10px]">
      <View
        class="items-center justify-center rounded-[7px] bg-primary"
        style={{ width: 24, height: 24, flexShrink: 0, marginTop: 1 }}
      >
        <Text class="text-[11px] text-primary-foreground" style={{ fontWeight: 650 }}>F</Text>
      </View>
      <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
        <View class="flex-row items-center gap-1.5 mb-[3px]">
          <Text class="text-[11.5px] text-muted-foreground">Forge</Text>
          <Chip label="Agent" />
        </View>

        <If when={props.error() !== null}>
          <View class="flex-col gap-1.5 rounded-[10px] border border-danger bg-danger-weak px-3 py-2.5 my-1.5">
            <View class="flex-row items-center gap-1.5">
              <View class="text-danger">
                <Icon name="circle-alert" size={14} />
              </View>
              <Text class="text-[12.5px] text-danger" style={{ fontWeight: 600 }}>执行失败</Text>
            </View>
            <Text class="text-[12px] text-danger">{props.error() || ""}</Text>
            <View class="flex-row items-center gap-2 pt-1">
              <Btn onPress={() => s.retry(prompt())}>
                <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>重试</Text>
              </Btn>
              <Btn onPress={() => s.settingsOpen.set(true)}>
                <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>打开设置</Text>
              </Btn>
            </View>
          </View>
        </If>

        <If when={props.text() === "" && props.running() && props.tools().length === 0}>
          <Text class="text-[13px] text-muted-foreground" style={{ lineHeight: 21.5 }}>
            正在理解任务并检查项目…
            <Text class="text-primary animate-pulse">▍</Text>
          </Text>
        </If>

        <If when={props.text() !== ""}>
          <Text class="text-[13px] text-foreground" style={{ lineHeight: 21.5 }}>
            {props.text()}
            <Text class="text-primary animate-pulse">{props.running() ? "▍" : ""}</Text>
          </Text>
        </If>

        <Each of={props.tools()} key={(tool, i) => props.turnKey + ":" + tool.key + ":" + i}>
          {(tool, i) => {
            const k = () => props.turnKey + ":" + tool().key + ":" + String(i());
            return (
              <ToolRow
                tool={() => tool()}
                expanded={() => isExpanded(k())}
                onToggle={() => toggleTool(k())}
              />
            );
          }}
        </Each>

        <If when={props.plan() !== null}>
          <PlanCard
            plan={() => props.plan() as RunPlan}
            onRunTeam={() => s.usePlanForTeam(props.plan())}
          />
        </If>

        <If when={props.diffs().length > 0}>
          <DiffCard diffs={props.diffs} fileCount={() => (props.files().length > 0 ? props.files().length : props.diffs().length)} />
        </If>

        <If when={props.verification() !== null}>
          <VerificationCard item={() => props.verification() as VerificationItem} />
        </If>

        <If when={props.pending() !== null}>
          <ApprovalCard
            pending={() => props.pending() as PendingApproval}
            onDecide={(id, allow) => void s.approve(id, allow)}
          />
        </If>
      </View>
    </View>
  );
}

export function ChatPanel(props: { state: AppState }) {
  const s = props.state;
  const inputRef = signal<InputRef>();
  const scrollRef = signal<ScrollRef>();
  const autoScroll = signal(true);
  let lastTurnCount = 0;
  let lastSelected: string | null = null;

  effect(() => {
    const list = s.turns();
    const sel = s.selectedRun();
    if (sel !== lastSelected) {
      lastSelected = sel;
      autoScroll.set(true);
    }
    if (list.length > lastTurnCount) autoScroll.set(true);
    lastTurnCount = list.length;
    const lv = s.live();
    if (lv) {
      // track streaming changes so the thread follows the tail
      lv.text.length;
      lv.tools.length;
    }
    if (autoScroll()) scrollRef()?.scrollToEnd({ animated: false });
  });

  const doSend = () => {
    autoScroll.set(true);
    void s.send();
  };

  const suggest = (prompt: string) => {
    s.draft.set(prompt);
    inputRef()?.focus();
  };

  const title = () => {
    const list = s.turns();
    if (list.length > 0) return list[list.length - 1].prompt;
    if (s.runMeta() && s.runMeta()!.request) return s.runMeta()!.request || "新任务";
    return "新任务";
  };

  const headerStatus = () => {
    if (s.live() && s.live()!.pendingApproval) return "waiting_approval";
    if (s.busy()) return "executing";
    if (s.selectedRun()) return s.runMeta()?.status || "completed";
    return "idle";
  };
  const headerStatusLabel = () => (headerStatus() === "idle" ? "就绪" : statusLabel(headerStatus()));
  const strategy = () => {
    const st = s.runMeta()?.strategy || "focused";
    return st.charAt(0).toUpperCase() + st.slice(1);
  };
  const approvalChip = () => {
    const policy = s.settings().approvalPolicy;
    if (policy === "ask") return "每次写入前询问";
    if (policy === "readonly") return "只读模式";
    return "项目内自动允许写入";
  };

  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View
        class="flex-row items-center gap-2 border-b border-border bg-surface px-4"
        style={{ height: 44, flexShrink: 0 }}
      >
        <Text class="text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
          {title()}
        </Text>
        <Chip label={strategy()} tone="accent" />
        <Chip label={headerStatusLabel()} tone={statusTone(headerStatus())} />
        <IconBtn
          name="panel-left"
          label="收起/展开检查器"
          size={15}
          onPress={() => s.inspectorOpen.update((v) => !v)}
          testID="toggle-inspector"
        />
      </View>

      <If when={s.notice() !== ""}>
        <View class="flex-row items-center gap-1.5 border-b border-border bg-surface-2 px-4 py-1.5">
          <View class="text-muted-foreground">
            <Icon name="circle-alert" size={12} />
          </View>
          <Text class="text-[11.5px] text-muted-foreground">{s.notice()}</Text>
        </View>
      </If>

      <Scroll
        ref={scrollRef}
        class="flex-1"
        style={{ minHeight: 0 }}
        onScrollDragStart={() => autoScroll.set(false)}
      >
        <View
          class="flex-col gap-4"
          style={{ width: "100%", maxWidth: 820, alignSelf: "center", paddingLeft: 16, paddingRight: 16, paddingTop: 20, paddingBottom: 24 }}
        >
          <If when={s.turns().length === 0 && !s.busy()}>
            <View class="flex-col items-center gap-2.5 px-4" style={{ maxWidth: 560, alignSelf: "center", paddingTop: 56 }}>
              <Text class="text-[20px] text-foreground" style={{ fontWeight: 700, letterSpacing: -0.4 }}>
                今天想让 Forge 做什么？
              </Text>
              <Text class="text-[13px] text-muted-foreground text-center" style={{ lineHeight: 21 }}>
                选择项目，描述任务。Forge 会阅读代码、修改文件、运行验证，并把每一步都展示给你。
              </Text>
              <View class="flex-row flex-wrap justify-center gap-2 pt-2">
                <Each of={SUGGESTIONS} key={(x) => x.label}>
                  {(item) => (
                    <Btn variant="suggest" onPress={() => suggest(item().prompt)}>
                      <Text class="text-[12px] text-foreground">{item().label}</Text>
                    </Btn>
                  )}
                </Each>
              </View>
            </View>
          </If>

          <Each of={s.turns()} key={(t) => t.id}>
            {(turn) => {
              const isLive = () => turn().live;
              const text = () => (isLive() && s.live() ? s.live()!.text : turn().text);
              const tools = () => {
                if (isLive() && s.live()) {
                  const lv = s.live() as LiveRun;
                  return lv.tools.map((t, i) => toUiTool(t, i));
                }
                return turn().tools;
              };
              const running = () => {
                if (isLive()) return s.live() ? s.live()!.running : turn().running;
                return false;
              };
              const error = () => (isLive() && s.live() ? s.live()!.error : turn().error);
              const pending = () => (isLive() && s.live() ? s.live()!.pendingApproval : turn().pendingApproval);
              return (
                <View class="flex-col gap-4">
                  <View class="flex-row gap-[10px]">
                    <View
                      class="items-center justify-center rounded-[7px] bg-border"
                      style={{ width: 24, height: 24, flexShrink: 0, marginTop: 1 }}
                    >
                      <Text class="text-[11px] text-muted-foreground" style={{ fontWeight: 650 }}>你</Text>
                    </View>
                    <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
                      <View class="flex-row items-center gap-1.5 mb-[3px]">
                        <Text class="text-[11.5px] text-muted-foreground">你</Text>
                      </View>
                      <View class="rounded-[10px] border border-border bg-surface px-3 py-[9px]">
                        <Text class="text-[13px] text-foreground" style={{ lineHeight: 19.5 }}>{turn().prompt}</Text>
                        <If when={(turn().attachments || []).length > 0}>
                          <View class="flex-row flex-wrap gap-1.5 pt-2 mt-2 border-t border-border">
                            <Each of={turn().attachments || []} key={(a, i) => a.name + ":" + i}>
                              {(att) => <AttachmentChip att={() => att()} />}
                            </Each>
                          </View>
                        </If>
                      </View>
                    </View>
                  </View>

                  <AgentMessage
                    s={s}
                    turn={turn}
                    text={text}
                    tools={tools}
                    running={running}
                    error={error}
                    diffs={() => turn().diffs}
                    files={() => turn().files}
                    verification={() => turn().verification}
                    plan={() => turn().plan}
                    pending={pending}
                    turnKey={turn().id}
                  />
                </View>
              );
            }}
          </Each>
        </View>
      </Scroll>

      <View class="items-center" style={{ flexShrink: 0, paddingLeft: 16, paddingRight: 16, paddingTop: 10, paddingBottom: 14 }}>
        <View
          class="flex-col gap-1.5 rounded-[12px] border border-border-strong bg-surface pl-3 pr-2 pt-2 pb-1.5 focus-within:border-primary"
          style={{ width: "100%", maxWidth: 820, boxShadow: "0 1px 2px rgba(16,24,40,0.04)" }}
        >
          <If when={s.attachments().length > 0}>
            <View class="flex-row flex-wrap gap-1.5 pt-0.5">
              <Each of={s.attachments()} key={(a) => a.id}>
                {(att) => <PendingAttachmentTile att={() => att()} onRemove={() => s.removeAttachment(att().id)} />}
              </Each>
            </View>
          </If>
          <Input
            ref={inputRef}
            value={s.draft()}
            onChange={(e) => s.draft.set(e.value)}
            onSubmit={() => {
              if (!s.busy()) doSend();
            }}
            placeholder="描述你要完成的任务… 例如：修复登录后状态丢失的问题"
            accessibilityLabel="任务描述"
            testID="composer-input"
            multiline
            submitBehavior="submit"
            class="bg-transparent text-[13.5px] text-foreground placeholder:text-faint"
            style={{ minHeight: 22, maxHeight: 160, paddingVertical: 2, paddingHorizontal: 0, lineHeight: 21 }}
          />
          <View class="flex-row items-center gap-1.5">
            <IconBtn name="paperclip" label="添加文件" size={15} onPress={() => void s.pickFiles()} testID="attach-file" />
            <IconBtn name="image" label="添加图片" size={15} onPress={() => void s.pickImages()} testID="attach-image" />
            <IconBtn name="clipboard" label="粘贴图片" size={15} onPress={() => void s.pasteImage()} testID="attach-clipboard" />
            <View class="bg-border" style={{ width: 1, height: 18, marginLeft: 2, marginRight: 2, flexShrink: 0 }} />
            <Chip label={approvalChip()} />
            <Chip label="Enter 发送 · Shift+Enter 换行" />
            <View class="flex-1" />
            <If
              when={s.busy()}
              else={
                <Btn
                  variant="send"
                  disabled={s.draft().trim() === "" && s.attachments().length === 0}
                  onPress={doSend}
                  accessibilityLabel="发送"
                  testID="send-button"
                >
                  <Icon name="send" size={15} />
                </Btn>
              }
            >
              <Btn variant="stop" onPress={() => void s.cancel()} accessibilityLabel="停止" testID="stop-button">
                <Icon name="square" size={12} />
              </Btn>
            </If>
          </View>
        </View>
      </View>
    </View>
  );
}
