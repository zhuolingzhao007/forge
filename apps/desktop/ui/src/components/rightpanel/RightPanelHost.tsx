import { View } from "nsh";
import type { AppState } from "../../store";
import { CostRunPanel } from "./CostRunPanel";
import { EvolutionDetailPanel } from "./EvolutionDetailPanel";
import { GitCommitPanel } from "./GitCommitPanel";
import { SkillPreviewPanel } from "./SkillPreviewPanel";
import { TaskCockpit } from "./TaskCockpit";

/**
 * Unified right-panel slot, switched by the current page: chat/team task
 * cockpit, Git commit composer, Evolution proposal detail, skill content, or
 * the selected cost run. Pages without a panel render full width.
 */
export function RightPanelHost(props: { state: AppState }) {
  const s = props.state;
  const isOpen = (page: string) => s.rightPanelClosed()[page] !== true;
  const hasTask = () =>
    s.turns().length > 0 ||
    s.selectedRun() !== null ||
    s.busy() ||
    s.live() !== null ||
    s.runMeta() !== null ||
    s.teamRun() !== null;
  return (
    <View class="flex-row" style={{ flexShrink: 0, minHeight: 0 }}>
      <If
        when={
          (s.nav() === "chat" || s.nav() === "team") &&
          isOpen(s.nav()) &&
          (hasTask() || s.project() !== null)
        }
      >
        <TaskCockpit state={s} />
      </If>
      <If when={s.nav() === "evolution" && isOpen("evolution")}>
        <EvolutionDetailPanel state={s} />
      </If>
      <If when={s.nav() === "skills" && isOpen("skills")}>
        <SkillPreviewPanel state={s} />
      </If>
      <If when={s.nav() === "git" && isOpen("git") && s.project() !== null}>
        <GitCommitPanel state={s} />
      </If>
      <If when={s.nav() === "cost" && isOpen("cost")}>
        <CostRunPanel state={s} />
      </If>
    </View>
  );
}
