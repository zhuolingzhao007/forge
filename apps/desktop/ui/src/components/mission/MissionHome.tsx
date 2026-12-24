import { Text, View, signal } from "nsh";
import type { InputRef } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { pipelineLabel, relativeTime, statusLabel, statusTone } from "../../ui/format";
import { autonomyGuide, autonomyShortLabel, pipelineGuide } from "../../lib/teamConcepts";
import { PageScroll } from "../../ui/page";
import { Btn, Chip } from "../../ui/primitives";
import { ConfirmModePopover } from "../timeline/ConfirmModePopover";
import { Composer } from "../Composer";
import { TeamConceptsPopover } from "./TeamConceptsPopover";

const PIPELINES = ["quick", "standard", "full", "bugfix", "refactor"];

export function MissionHome(props: { s: AppState }) {
  const s = props.s;
  const creating = signal(false);
  const draft = signal("");
  const inputRef = signal<InputRef | undefined>(undefined);
  const pipeline = signal("standard");
  const currentGuide = () => pipelineGuide(pipeline());
  const list = () => s.missions();
  const submit = () => {
    const text = draft().trim();
    if (!text) {
      s.setNotice("请描述团队任务的目标");
      return;
    }
    draft.set("");
    creating.set(false);
    void s.createMission(text, pipeline(), undefined, s.missionConfirmMode());
  };
  return (
<View class="flex-col flex-1" style={{ minHeight: 0 }}>
          <PageScroll gap={10}>
            <If
              when={creating()}
              else={
                <View class="flex-row items-center gap-2">
                  <Btn variant="primary" onPress={() => creating.set(true)} testID="mission-new">
                    <Icon name="plus" size={12} />
                    <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>新建团队任务</Text>
                  </Btn>
                  <Text class="text-[11.5px] text-muted-foreground">目标 → 计划 → 并行执行 → 结果，都在同一个团队任务里</Text>
                </View>
              }
            >
              <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface p-3.5">
                <View class="flex-row items-center gap-2">
                  <View class="text-accent"><Icon name="git-branch" size={15} /></View>
                  <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>新建团队任务</Text>
                  <Text class="text-[11.5px] text-muted-foreground">在下方输入目标；支持 @ 引用文件、/ 调用技能，底部可选择项目、模型、思考程度与审批策略</Text>
                </View>
                <View class="flex-row flex-wrap items-center gap-1.5">
                  <Text class="text-[11.5px] text-muted-foreground pr-1">流程模板</Text>
                  <Each of={PIPELINES} key={(p) => p}>
                    {(p) => (
                      <Btn variant="pill" active={pipeline() === p()} onPress={() => pipeline.set(p())} testID={"mission-pipeline-" + p()}>
                        <Text class="text-[12px] text-foreground">{pipelineLabel(p())}</Text>
                      </Btn>
                    )}
                  </Each>
                  <View class="flex-1" />
                  <Text class="text-[11.5px] text-muted-foreground">确认频率</Text>
                  <ConfirmModePopover
                    value={s.missionConfirmMode}
                    onChange={(m) => void s.setMissionConfirmMode(m)}
                  />
                  <TeamConceptsPopover
                    triggerTestID="mission-guide-trigger"
                    activePipeline={pipeline}
                    onGoVerify={() => s.selectNav("verify")}
                  />
                </View>
                <View class="rounded-[8px] bg-surface-2 px-3 py-2 flex-col gap-1" testID="mission-pipeline-guide">
                  <View class="flex-row items-start justify-between gap-3">
                    <Text class="text-[12px] text-foreground flex-1" style={{ fontWeight: 550, lineHeight: 17, minWidth: 0 }}>
                      {currentGuide().label}：{currentGuide().summary}
                    </Text>
                    <Text class="font-mono text-[11px] text-muted-foreground" style={{ flexShrink: 0 }}>{currentGuide().flow}</Text>
                  </View>
                  <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>
                    适合：{currentGuide().bestFor}　·　模板只决定阶段，何时停下来问你由右侧「确认频率」决定。
                  </Text>
                </View>
              </View>
            </If>
            <If when={list().length === 0}>
              <View class="flex-col items-center pt-12 gap-1.5">
                <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>还没有团队任务</Text>
                <Text class="text-[12.5px] text-muted-foreground">点击「新建团队任务」描述目标，计划与执行都会归在这个任务下。</Text>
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
                    accessibilityLabel={autonomyGuide(m().autonomy).title + "（自治度，非验证等级）"}
                    testID={"mission-autonomy-label-" + m().id}
                  >
                    {autonomyShortLabel(m().autonomy)} · {relativeTime(m().updatedAt)}
                  </Text>
                </View>
              )}
            </Each>
          </PageScroll>
          <If when={creating()}>
            <Composer
              s={s}
              draft={draft}
              inputRef={inputRef}
              placeholder="描述团队任务目标… 输入 @ 引用文件或符号，/ 调用技能"
              submitLabel="创建团队任务"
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
          </If>
        </View>
  );
}
