import { computed, effect, reduceMotion, signal, View, type ViewRef } from "nsh";
import type { AppState } from "../../store";
import { MOTION, PANEL_IN } from "../../ui/motion";
import { EntryView } from "../../ui/MotionView";
import { GitCommitPanel } from "./GitCommitPanel";
import { TaskCockpit } from "./TaskCockpit";
import { ApprovalDetailPanel } from "./ApprovalDetailPanel";

/**
 * Unified right-panel slot for workbench pages: chat task cockpit, team approval
 * detail, or Git commit composer. Pages without a panel render full width.
 */
export function RightPanelHost(props: { state: AppState }) {
  const s = props.state;
  const isOpen = (page: string) => s.rightPanelClosed()[page] !== true;
  const hasTask = () =>
    s.turns().length > 0 ||
    s.selectedRun() !== null ||
    s.busy() ||
    s.live() !== null ||
    s.runMeta() !== null;
  const panel = computed(() => {
    const page = s.nav();
    if (page === "chat" && s.selectedMissionId() && s.approvalDetailOpen() && s.approvalDetailItem()) return "mission";
    if (page === "chat" && s.standaloneMission()) return null;
    if (!isOpen(page)) return null;
    if (page === "chat" && (hasTask() || s.project() !== null || s.approvalDetailOpen())) return "chat";
    if (page === "git" && s.project() !== null) return "git";
    return null;
  });
  const slot = signal<ViewRef>();
  let previousPage = s.nav();
  let previousClosed = !isOpen(previousPage);
  effect(() => {
    const page = s.nav();
    const closed = !isOpen(page);
    if (page === previousPage && closed !== previousClosed && !reduceMotion()) {
      // Only this slot's resize moves its neighbours; streamed content stays immediate.
      slot()?.animateLayout({ type: "easeInEaseOut", duration: MOTION.slow });
    }
    previousPage = page;
    previousClosed = closed;
  });
  return (
    <View
      ref={slot}
      testID="right-panel-slot"
      class="flex-row overflow-hidden"
      style={{ flexShrink: 0, minHeight: 0 }}
    >
      <Each of={panel() ? [panel()] : []}>
        {(kind) => (
          <EntryView preset={PANEL_IN} class="flex-1 flex-row" style={{ minHeight: 0 }}>
            <If when={kind() === "chat"}><TaskCockpit state={s} /></If>
            <If when={kind() === "mission"}>
              <ApprovalDetailPanel
                s={s}
                onClose={() => {
                  s.approvalSideDismissed.set(true);
                  s.approvalDetailOpen.set(false);
                }}
              />
            </If>
            <If when={kind() === "git"}><GitCommitPanel state={s} /></If>
          </EntryView>
        )}
      </Each>
    </View>
  );
}
