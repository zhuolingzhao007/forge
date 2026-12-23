import { effect, Scroll, signal, Text, View } from "nsh";
import type { InputRef, ScrollRef } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { statusLabel, statusTone, strategyLabel } from "../../ui/format";
import { NoticeBar, PageContent, PageHeader, PageView } from "../../ui/page";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { Composer } from "../Composer";
import { TeamRunView } from "../team/TeamRunView";
import { ChatTurn } from "./ChatTurn";
import { PendingInteractionDock } from "./PendingInteractionDock";
import { QueuedFollowUp } from "./QueuedFollowUp";

const SUGGESTIONS = [
  { label: "修复一个 Bug", prompt: "修复一个 Bug：" },
  { label: "增加一个功能", prompt: "增加一个功能：" },
  { label: "重构某个模块", prompt: "重构某个模块：" },
  { label: "解释这段代码", prompt: "解释这段代码：" },
];

export function ChatPanel(props: { state: AppState }) {
  const s = props.state;
  const inputRef = signal<InputRef>();
  const scrollRef = signal<ScrollRef>();
  const autoScroll = signal(true);
  let lastTurnCount = 0;
  let lastQueueCount = 0;
  let lastSelected: string | null = null;
  let lastExpanded: Record<string, boolean> = {};

  effect(() => {
    const list = s.turns();
    const sel = s.selectedRun();
    if (sel !== lastSelected) {
      lastSelected = sel;
      autoScroll.set(true);
    }
    if (list.length > lastTurnCount) autoScroll.set(true);
    lastTurnCount = list.length;
    const queued = s.followUps();
    if (queued.length > lastQueueCount) autoScroll.set(true);
    lastQueueCount = queued.length;
    const expanded = s.expandedTools();
    if (expanded !== lastExpanded) {
      // Reveal newly expanded detail in the latest turn; leave history browsing alone.
      const latest = list[list.length - 1];
      if (latest && Object.keys(expanded).some((key) => key.startsWith(latest.id + ":") && expanded[key])) {
        autoScroll.set(true);
      }
      lastExpanded = expanded;
    }
    const lv = s.live();
    if (lv) {
      // track streaming changes so the thread follows the tail
      lv.text.length;
      lv.tools.length;
      const segments = lv.segments || [];
      for (const seg of segments) {
        if (seg.type === "text" || seg.type === "thinking") seg.text.length;
      }
    }
    const team = s.teamRun();
    if (team) {
      team.status;
      team.tasks.length;
    }
    if (autoScroll()) scrollRef()?.scrollToEnd({ animated: false });
  });

  const parseLeadingSkills = (raw: string): { ids: string[]; rest: string } => {
    const availableSkills = s.skills();
    const ids: string[] = [];
    let rest = raw.trim();
    while (rest.startsWith("/") && ids.length < 8) {
      const match = rest.match(/^\/([A-Za-z0-9_-]+)(?:\s+|$)/);
      if (!match) break;
      const id = match[1];
      if (!availableSkills.some((skill) => skill.id === id)) break;
      ids.push(id);
      rest = rest.slice(match[0].length).trimStart();
    }
    return { ids, rest };
  };

  const doSend = () => {
    const command = s.draft().trim();
    if (command === "/compact") {
      s.draft.set("");
      void s.compactContext();
      return;
    }
    if (command === "/new") {
      s.draft.set("");
      s.newTask();
      return;
    }
    if (command === "/stop") {
      s.draft.set("");
      void s.cancel();
      return;
    }
    const { ids: skillIds, rest } = parseLeadingSkills(command);
    if (skillIds.length > 0) {
      if (!rest) {
        s.setNotice("请在技能后输入任务描述，例如 /" + skillIds[0] + " 帮我审查这次改动");
        return;
      }
      s.draft.set("");
      autoScroll.set(true);
      void s.send(rest, skillIds);
      return;
    }
    if (command.startsWith("/") && !command.includes(" ")) {
      s.setNotice(`未知命令或技能：${command}（输入 / 查看可用命令与技能）`);
      return;
    }
    autoScroll.set(true);
    void s.send();
  };

  const queueDraft = () => {
    const { ids, rest } = parseLeadingSkills(s.draft());
    if (ids.length > 0) {
      if (!rest) {
        s.setNotice("请在技能后输入任务描述后再排队");
        return;
      }
      s.draft.set(rest);
      s.queueFollowUp(ids);
      return;
    }
    s.queueFollowUp();
  };

  const suggest = (prompt: string) => {
    s.draft.set(prompt);
    inputRef()?.focus();
  };

  const title = () => {
    const list = s.turns();
    if (list.length > 0) return list[0].prompt;
    const team = s.teamRun();
    if (team && team.objective) return team.objective;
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
  const strategy = () => strategyLabel(s.runMeta()?.strategy || "focused");
  const contextUsage = () => (s.live() && s.live()!.contextUsage ? s.live()!.contextUsage : s.contextUsage());
  const contextLabel = () => {
    const cu = contextUsage();
    if (!cu || !cu.contextWindow) return "";
    if (cu.tokens === null || cu.tokens === undefined) return "上下文 已压缩";
    const pct = cu.percent !== null && cu.percent !== undefined ? cu.percent : (cu.tokens / cu.contextWindow) * 100;
    return `上下文 ${Math.round(pct)}%`;
  };
  const contextTone = () => {
    const cu = contextUsage();
    if (!cu || cu.tokens === null || cu.tokens === undefined || !cu.contextWindow) return "text-muted-foreground";
    const pct = cu.percent !== null && cu.percent !== undefined ? cu.percent : (cu.tokens / cu.contextWindow) * 100;
    if (pct >= 90) return "text-danger";
    if (pct >= 75) return "text-warning";
    return "text-muted-foreground";
  };
  const INTERRUPTED = ["executing", "verifying", "recovering", "paused", "created"];
  const interrupted = () => {
    if (s.busy() || s.teamRun() !== null) return null;
    const meta = s.runMeta();
    if (!meta || !meta.id || !INTERRUPTED.includes(meta.status)) return null;
    return meta;
  };

  return (
    <PageView>
      <PageHeader>
        <Text class="text-[13px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>
          {title()}
        </Text>
        <If when={contextLabel() !== ""}>
          <Btn
            variant="pill"
            disabled={s.busy()}
            onPress={() => void s.compactContext()}
            accessibilityLabel="上下文用量，点击压缩上下文"
            testID="context-compact"
            style={{ height: 26 }}
          >
            <Text class={"text-[11px] " + contextTone()} style={{ fontWeight: 550 }}>{contextLabel()}</Text>
          </Btn>
        </If>
        <Chip label={strategy()} tone="accent" />
        <Chip label={headerStatusLabel()} tone={statusTone(headerStatus())} />
        <If when={!!(s.threadId() || s.selectedRun())}>
          <IconBtn
            name="file"
            label="导出任务"
            size={15}
            onPress={() => void s.openExport((s.threadId() || s.selectedRun()) as string)}
            testID="export-task"
          />
        </If>
        <IconBtn
          name="panel-left"
          label="收起/展开任务面板"
          size={15}
          onPress={() => s.toggleRightPanel("chat")}
          testID="toggle-inspector"
        />
      </PageHeader>

      <NoticeBar message={() => s.notice()} />

      <If when={interrupted() !== null}>
        <View class="flex-row items-center gap-2 border-b border-warning bg-warning-weak px-4 py-2">
          <View class="text-warning">
            <Icon name="circle-alert" size={13} />
          </View>
          <Text class="text-[12px] text-warning flex-1">
            上次运行被中断（{statusLabel(interrupted()!.status)}），可继续完成任务。
          </Text>
          <Btn variant="pill" onPress={() => void s.resumeInterrupted()} testID="resume-interrupted">
            <Icon name="play" size={11} />
            <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>继续任务</Text>
          </Btn>
        </View>
      </If>

      <Scroll
        ref={scrollRef}
        class="flex-1"
        style={{ minHeight: 0 }}
        onScrollDragStart={() => autoScroll.set(false)}
      >
        <PageContent gap={16} selectable={true}>
          <If when={s.turns().length === 0 && !s.busy() && s.teamRun() === null}>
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
              <Btn variant="pill" onPress={() => s.openOnboarding()} testID="onboarding-open-empty">
                <Icon name="sparkles" size={12} />
                <Text class="text-[11.5px] text-muted-foreground">查看新手引导</Text>
              </Btn>
            </View>
          </If>

          <Each of={s.turns()} key={(t) => t.id}>
            {(turn) => <ChatTurn s={s} turn={() => turn()} />}
          </Each>

          <Each of={s.followUps()} key={(item) => item.id}>
            {(item) => <QueuedFollowUp item={() => item()} onRemove={() => s.removeFollowUp(item().id)} />}
          </Each>

          <If when={s.teamRun() !== null}>
            <TeamRunView s={s} />
          </If>
        </PageContent>
      </Scroll>

      <View class="relative" style={{ flexShrink: 0, overflow: "visible" }}>
        <PendingInteractionDock s={s} />
        <Composer
          s={s}
          draft={s.draft}
          inputRef={inputRef}
          placeholder={s.busy()
            ? "输入追问，Enter 排队，当前回复结束后自动发送…（输入 @ 引用文件或符号）"
            : "描述你要完成的任务… 输入 @ 引用文件或符号，例如：修复登录后状态丢失的问题"}
          busy={s.busy}
          canStop={true}
          onSend={() => doSend()}
          onQueue={() => queueDraft()}
          onStop={() => void s.cancel()}
          model={s.model}
          onModelChange={s.setModel}
          agent={s.agent}
          onAgentChange={s.setAgent}
          thinking={s.thinkingLevel}
          onThinkingChange={s.setThinkingLevel}
          policy={s.approvalPolicy}
          onPolicyChange={(v) => void s.setApprovalPolicy(v)}
          locked={() => false}
          attachments={{
            list: s.attachments,
            remove: s.removeAttachment,
            pickFiles: s.pickFiles,
            pickImages: s.pickImages,
            pasteClipboard: s.pasteClipboard,
            handlePaste: s.handlePaste,
          }}
        />
      </View>
    </PageView>
  );
}

