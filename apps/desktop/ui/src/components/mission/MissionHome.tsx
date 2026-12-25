import { Text, View, signal } from "nsh";
import type { InputRef } from "nsh";
import type { AppState } from "../../store";
import { pipelineLabel, relativeTime, statusLabel, statusTone } from "../../ui/format";
import { autonomyShortLabel, pipelineGuide } from "../../lib/teamConcepts";
import { PageScroll } from "../../ui/page";
import { Btn, Chip } from "../../ui/primitives";
import { Composer } from "../Composer";

export function MissionHome(props: { s: AppState }) {
  const s = props.s;
  const draft = signal("");
  const inputRef = signal<InputRef | undefined>(undefined);
  const pipeline = signal("quick");
  const list = () => s.missions();

  const supervisionLabel = () => {
    switch (s.missionConfirmMode()) {
      case "key":
        return "先审计划";
      case "strict":
        return "每步确认";
      default:
        return "自动执行";
    }
  };
  const cycleSupervision = () => {
    const next =
      s.missionConfirmMode() === "auto" ? "key" : s.missionConfirmMode() === "key" ? "strict" : "auto";
    void s.setMissionConfirmMode(next);
  };
  const cyclePipeline = () => {
    const order = ["quick", "standard", "bugfix", "refactor", "full"];
    const idx = order.indexOf(pipeline());
    pipeline.set(order[(idx + 1) % order.length]);
  };

  const submit = () => {
    const text = draft().trim();
    if (!text) {
      s.setNotice("请描述团队任务的目标");
      return;
    }
    draft.set("");
    void s.createMission(text, pipeline(), undefined, s.missionConfirmMode());
  };
  return (
    <View class="flex-col flex-1" style={{ minHeight: 0 }}>
      <PageScroll gap={10}>
        <View class="flex-row items-center gap-2 px-1">
          <Text class="text-[12px] text-muted-foreground">团队任务：自动并行拆分、隔离执行与验证；明确的小任务直接执行无需等待计划审批</Text>
          <View class="flex-1" />
          <Btn variant="pill" onPress={cyclePipeline} testID="mission-pipeline-cycle" style={{ height: 28 }}>
            <Text class="text-[12px] text-foreground">模式：{pipelineLabel(pipeline())}</Text>
          </Btn>
          <Btn variant="pill" onPress={cycleSupervision} testID="mission-supervision-cycle" style={{ height: 28 }}>
            <Text class="text-[12px] text-foreground">监管：{supervisionLabel()}</Text>
          </Btn>
          <Text class="text-[11px] text-faint" testID="mission-pipeline-guide">{pipelineGuide(pipeline()).label}</Text>
        </View>
        <If when={list().length === 0}>
          <View class="flex-col items-center pt-12 gap-1.5">
            <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有团队任务</Text>
            <Text class="text-[12.5px] text-muted-foreground">直接在下方输入目标并发送，或点击「新建团队任务」聚焦输入框。</Text>
          </View>
        </If>
        <Each of={list()} key={(m) => m.id}>
          {(m) => (
            <View
              class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3 transition duration-150 hover:border-border-strong hover:bg-surface-2 active:scale-[0.99]"
              role="button"
              accessibilityLabel={"打开团队任务 " + m().title}
              testID={"mission-open-" + m().id}
              onPress={() => void s.openMission(m().id)}
            >
              <View class="flex-col gap-1 flex-1" style={{ minWidth: 0 }}>
                <Text class="text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>{m().title}</Text>
                <Text class="text-[11.5px] text-muted-foreground truncate">{m().objective}</Text>
              </View>
              <Chip label={pipelineLabel(m().pipeline)} tone="accent" />
              <Chip label={statusLabel(m().status)} tone={statusTone(m().status)} />
              <Text
                class="text-[11px] text-faint"
                style={{ flexShrink: 0 }}
                testID={"mission-autonomy-label-" + m().id}
              >
                {autonomyShortLabel(m().autonomy)} · {relativeTime(m().updatedAt)}
              </Text>
            </View>
          )}
        </Each>
      </PageScroll>
      <Composer
        s={s}
        draft={draft}
        inputRef={inputRef}
        placeholder="描述团队任务目标… 输入 @ 引用文件或符号，/ 调用技能"
        submitLabel="执行团队任务"
        submitIcon="play"
        busy={() => false}
        onSend={submit}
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
        idPrefix="mission-"
      />
    </View>
  );
}

