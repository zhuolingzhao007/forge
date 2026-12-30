import { effect, reduceMotion, signal, Text, View } from "nsh";
import { Dialog } from "../ui/overlays";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { projectPathLabel } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";
import { AnimatedIcon, EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN, MOTION } from "../ui/motion";

const CAPABILITIES = [
  { icon: "message-square", title: "对话与计划审批", desc: "多步任务先出计划，批准后再执行；工具调用按过程分块展示。" },
  { icon: "git-branch", title: "并行任务与追问队列", desc: "多个任务同时运行，追问会排队并在当前回复结束后自动发送。" },
  { icon: "shield-check", title: "审阅与撤销", desc: "逐文件/逐块接受或拒绝修改，多步回滚，审批记忆与命令沙箱。" },
  { icon: "sparkles", title: "工程工作台", desc: "代码图、Git 面板、技能管理、MCP 工具与成本可观测面板。" },
];

const TIPS = [
  "在输入框输入 @ 引用项目里的文件或符号，自动补全后插入到光标处。",
  "对话框底部可切换项目、模型、Agent 预设、思考程度和审批策略（仅作用于当前对话）。",
  "右侧任务面板会展示任务状态、需要处理的事项、验收与修改文件；各页面都有自己的右侧详情。",
  "侧栏「工程」里有 Git、技能、成本、代码图和工作区；「设置」里可配置模型、MCP 与命令沙箱。",
];

function StepDots(props: { step: () => number }) {
  return (
    <View class="flex-row items-center gap-1.5">
      <Each of={[0, 1, 2]} key="index">
        {(i) => (
          <View
            class={i() === props.step() ? "rounded-full bg-primary" : "rounded-full bg-border"}
            style={{ width: i() === props.step() ? 18 : 6, height: 6, transitionProperty: "width, background-color", transitionDuration: reduceMotion() ? 0 : MOTION.slow }}
          />
        )}
      </Each>
    </View>
  );
}

function CheckRow(props: { ok: () => boolean; label: string; detail: () => string }) {
  return (
    <View class="flex-row items-center gap-2 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
      <View class={props.ok() ? "text-success" : "text-warning"}>
        <AnimatedIcon identity={props.ok()} name={props.ok() ? "circle-check" : "circle-alert"} size={14} />
      </View>
      <View class="flex-col flex-1" style={{ minWidth: 0 }}>
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{props.label}</Text>
        <Text class="text-[11px] text-muted-foreground truncate">{props.detail()}</Text>
      </View>
    </View>
  );
}

/** First-run onboarding: welcome, environment checks, and first-task tips. */
export function OnboardingDialog(props: { state: AppState }) {
  const s = props.state;
  const step = signal(0);
  let autoShown = false;
  let wasOpen = false;
  effect(() => {
    if (!autoShown && s.dataDir() !== "" && s.projects().length === 0 && !s.settings().onboardingDone) {
      autoShown = true;
      s.onboardingOpen.set(true);
    }
  });
  effect(() => {
    const open = s.onboardingOpen();
    if (open && !wasOpen) step.set(0);
    wasOpen = open;
  });
  const next = () => step.set(Math.min(2, step() + 1));
  const prev = () => step.set(Math.max(0, step() - 1));
  const openSettings = () => {
    s.onboardingOpen.set(false);
    s.settingsOpen.set(true);
  };
  return (
    <Dialog
      open={s.onboardingOpen()}
      role="dialog"
      accessibilityLabel="新手引导"
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) void s.completeOnboarding();
      }}
      onCancel={() => void s.completeOnboarding()}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => void s.completeOnboarding()}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[16px] border border-border bg-surface"
          style={{
            width: 660,
            maxWidth: "94%",
            height: 470,
            maxHeight: "88%",
            boxShadow: "0 10px 30px rgba(16,24,40,0.18), 0 2px 8px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center gap-2 border-b border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <View class="text-accent">
              <Icon name="sparkles" size={15} />
            </View>
            <Text class="text-[13.5px] text-foreground flex-1" style={{ fontWeight: 600 }}>新手引导</Text>
            <StepDots step={step} />
            <Btn variant="pill" onPress={() => void s.completeOnboarding()} testID="onboarding-skip">
              <Text class="text-[11.5px] text-muted-foreground">跳过引导</Text>
            </Btn>
          </View>

          <SwitchView identity={step()} preset={DETAIL_IN} class="flex-1 flex-col px-5 py-4" style={{ minHeight: 0 }} testID="onboarding-step-content">
            <If when={step() === 0}>
              <View class="flex-col gap-3">
                <Text class="text-[20px] text-foreground" style={{ fontWeight: 700, letterSpacing: -0.3 }}>
                  欢迎使用 Forge
                </Text>
                <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 20 }}>
                  Forge 是本地优先的软件工程 Agent 平台：选择项目并描述任务，它会阅读代码、修改文件、运行验证，并把每一步展示给你。
                </Text>
                <View class="grid grid-cols-2 gap-2 pt-1">
                  <Each of={CAPABILITIES} key={(c) => c.title}>
                    {(cap, index) => (
                      <EntryView preset={CARD_IN} delay={index() * 35} class="flex-row items-start gap-2 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
                        <View class="text-accent" style={{ marginTop: 1 }}>
                          <Icon name={cap().icon} size={14} />
                        </View>
                        <View class="flex-col gap-0.5 flex-1" style={{ minWidth: 0 }}>
                          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{cap().title}</Text>
                          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{cap().desc}</Text>
                        </View>
                      </EntryView>
                    )}
                  </Each>
                </View>
              </View>
            </If>

            <If when={step() === 1}>
              <View class="flex-col gap-2.5">
                <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>连接工作区与运行时</Text>
                <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  确认下面几项就绪后就可以开始；未配置模型也可以在设置里稍后添加。
                </Text>
                <View class="flex-row gap-2 pt-1">
                  <View class="flex-1">
                    <CheckRow
                      ok={() => s.project() !== null}
                      label="工作区"
                      detail={() => (s.project() ? s.project()!.name + " · " + projectPathLabel(s.project()!.root) : "尚未打开项目，点击右侧按钮选择目录")}
                    />
                  </View>
                  <Btn variant="pill" onPress={() => void s.openProject()} testID="onboarding-open-project">
                    <Icon name="folder-open" size={12} />
                    <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>打开项目</Text>
                  </Btn>
                </View>
                <CheckRow
                  ok={() => s.backendOk()}
                  label="Rust 运行时与数据目录"
                  detail={() => `${s.backendOk() ? "已连接" : "未连接"} · ${s.dataDir() || "~/.forge"}`}
                />
                <View class="flex-row gap-2">
                  <View class="flex-1">
                    <CheckRow
                      ok={() => s.models().length > 0 && !s.modelConfigError()}
                      label="模型与供应商"
                      detail={() =>
                        s.modelConfigError()
                          ? s.modelConfigError() || "模型配置错误"
                          : `${s.models().length} 个模型 · ${s.providers().length} 个供应商`
                      }
                    />
                  </View>
                  <Btn variant="pill" onPress={openSettings} testID="onboarding-open-settings">
                    <Icon name="settings" size={12} />
                    <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>配置模型</Text>
                  </Btn>
                </View>
                <View class="flex-row items-center gap-1.5 rounded-[8px] border border-border bg-surface px-3 py-2">
                  <Chip label="Agent 预设" tone="accent" />
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                    {s.agents().length > 0 ? `${s.agents().length} 个可用预设` : "启动后自动加载内置 Agent"}
                  </Text>
                  <Chip label="MCP" />
                  <Text class="text-[11.5px] text-muted-foreground">
                    {s.mcpServers().length > 0 ? `${s.mcpServers().length} 个服务器` : "可选"}
                  </Text>
                </View>
              </View>
            </If>

            <If when={step() === 2}>
              <View class="flex-col gap-2.5">
                <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>开始第一个任务</Text>
                <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  几个能立刻提升效率的小技巧：
                </Text>
                <View class="flex-col gap-2">
                  <Each of={TIPS} key="index">
                    {(tip, i) => (
                      <View class="flex-row items-start gap-2 rounded-[8px] border border-border bg-surface-2 px-3 py-2">
                        <View class="items-center justify-center rounded-full bg-accent-weak" style={{ width: 18, height: 18, flexShrink: 0, marginTop: 1 }}>
                          <Text class="text-[10px] text-accent" style={{ fontWeight: 650 }}>{i() + 1}</Text>
                        </View>
                        <Text class="text-[12px] text-foreground flex-1" style={{ lineHeight: 18 }}>{tip()}</Text>
                      </View>
                    )}
                  </Each>
                </View>
                <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  {s.project()
                    ? `工作区已就绪：${s.project()!.name}。关闭引导后直接描述任务即可。`
                    : "还没有打开项目：可以在对话框底部的项目选择器里选择或打开项目。"}
                </Text>
              </View>
            </If>
          </SwitchView>

          <View class="flex-row items-center gap-2 border-t border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <Text class="text-[11px] text-faint">第 {step() + 1} / 3 步</Text>
            <View class="flex-1" />
            <If when={step() > 0}>
              <Btn variant="pill" onPress={prev} testID="onboarding-prev">
                <Text class="text-[12px] text-foreground">上一步</Text>
              </Btn>
            </If>
            <If when={step() < 2}>
              <Btn variant="primary" onPress={next} testID="onboarding-next">
                <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>下一步</Text>
              </Btn>
            </If>
            <If when={step() === 2}>
              <Btn variant="primary" onPress={() => void s.completeOnboarding()} testID="onboarding-done">
                <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>开始使用</Text>
              </Btn>
            </If>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
