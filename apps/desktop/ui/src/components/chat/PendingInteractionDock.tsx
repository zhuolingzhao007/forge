import { View } from "nsh";
import type { AppState } from "../../store";
import type { PendingApproval, PendingPlan, PendingQuestion } from "../../types";
import { ApprovalCard } from "./ApprovalCard";
import { PlanApprovalCard } from "./PlanApprovalCard";
import { QuestionCard } from "./QuestionCard";

/**
 * Pending chat interactions (approval / ask_user question / plan approval) docked
 * above the composer instead of inline in the transcript, so they stay in view
 * while the run is blocked on the user.
 */
export function PendingInteractionDock(props: { s: AppState }) {
  const s = props.s;
  const live = () => (s.live() ? s.live()! : null);
  const approval = () => (live()?.pendingApproval ?? null) as PendingApproval | null;
  const question = () => (live()?.pendingQuestion ?? null) as PendingQuestion | null;
  const plan = () => (live()?.pendingPlan ?? null) as PendingPlan | null;
  const any = () => approval() !== null || question() !== null || plan() !== null;
  return (
    <If when={any()}>
      <View
        class="absolute left-0 right-0 bottom-0 items-center"
        style={{
          paddingLeft: 16,
          paddingRight: 16,
          paddingBottom: 8,
          pointerEvents: "box-none",
          zIndex: 20,
        }}
      >
        <View class="flex-col" style={{ width: "100%", maxWidth: 840, pointerEvents: "auto" }}>
          <If when={approval() !== null}>
            <ApprovalCard
              pending={() => approval() as PendingApproval}
              onDecide={(id, allow, remember) => void s.approve(id, allow, remember)}
            />
          </If>
          <If when={question() !== null}>
            <QuestionCard
              question={() => question() as PendingQuestion}
              onAnswer={(answer) => void s.answerQuestion((question() as PendingQuestion).id, answer)}
            />
          </If>
          <If when={plan() !== null}>
            <PlanApprovalCard
              pending={() => plan() as PendingPlan}
              onDecide={(id, approved, feedback) => void s.decidePlan(id, approved, feedback)}
            />
          </If>
        </View>
      </View>
    </If>
  );
}
