import { mount, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import { createAppState } from "../../src/store";
import type { MissionDetail, MissionInboxItem, RunPlan } from "../../src/types";
import { ApprovalReviewPanel } from "../../src/components/timeline/ApprovalReviewPanel";
import { OutcomeCard } from "../../src/components/timeline/OutcomeCard";
import { PlanCard } from "../../src/components/chat/PlanCard";
import { Btn } from "../../src/ui/primitives";

const inbox = (id: string): MissionInboxItem => ({ id, kind: "tool_approval", blocking: true, payload: { tool: "edit_file", path: id + ".ts", summary: "修改 " + id }, status: "open", answer: null, createdAt: 1, answeredAt: null });

function MotionWorkflow() {
  const s = { ...createAppState() };
  const mode = signal("review");
  const requests = signal(0);
  const mission = signal<MissionDetail>({
    id: "mission-fixture", projectId: "project-fixture", parentId: null, forkSeq: null, title: "测试审批", objective: "完成任务", pipeline: "quick", autonomy: 1, status: "running", pauseReason: null, priority: 1, policy: {}, budget: {}, playbookId: null, triggerId: null, stages: [], tasks: [], attempts: [], gates: [], inbox: [inbox("A")], createdAt: 1, updatedAt: 1, finishedAt: null, lastSeq: 0, eventCount: 0,
  });
  const plan: RunPlan = { revision: 1, plan: { objective: "保留执行计划状态", tasks: [{ localId: "task-1", objective: "实现并验证" }] } };
  const cardStatus = signal<"completed" | "failed">("completed");
  let resolveRequest: (() => void) | undefined;
  s.answerInbox = async () => {
    requests.update((count) => count + 1);
    await new Promise<void>((resolve) => {
      resolveRequest = () => { s.setNotice("提交失败：离线"); resolve(); };
    });
  };
  return (
    <View class="flex-1 flex-col gap-3 p-5 bg-background" style={{ height: "100%" }}>
      <View class="flex-row gap-2">
        <Btn testID="workflow-review" onPress={() => mode.set("review")}><Text>审批</Text></Btn>
        <Btn testID="workflow-cards" onPress={() => mode.set("cards")}><Text>结果和计划</Text></Btn>
      </View>
      <If when={mode() === "review"}>
        <View class="flex-row gap-2">
          <Btn testID="workflow-unrelated-inbox" onPress={() => mission.update((current) => ({ ...current, inbox: [inbox("B"), ...current.inbox] }))}><Text>收到无关审批 B</Text></Btn>
          <Btn testID="workflow-fail-request" onPress={() => resolveRequest?.()}><Text>返回失败</Text></Btn>
          <Text testID="workflow-request-count">{"请求次数：" + requests()}</Text>
        </View>
        <ApprovalReviewPanel s={s} mission={mission} onClose={() => {}} onSetConfirmMode={() => {}} />
      </If>
      <If when={mode() === "cards"}>
        <Btn testID="workflow-result-fail" onPress={() => cardStatus.set("failed")}><Text>结果状态变化</Text></Btn>
        <PlanCard plan={() => plan} onRunTeam={() => {}} />
        <OutcomeCard status={cardStatus()} title={() => cardStatus() === "completed" ? "交付完成" : "验证失败"} summary={() => "结果摘要应在展开收起时保持原文"} files={() => ["src/main.ts"]} testID="workflow-outcome" />
      </If>
    </View>
  );
}

mount(() => <Window id="main"><MotionWorkflow /></Window>);
