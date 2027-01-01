import { computed, mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { createAppState, type NavPage } from "./src/store";
import { PageOutlet, type Page } from "./src/ui/PageOutlet";
import { TopBar } from "./src/components/TopBar";
import { Sidebar } from "./src/components/Sidebar";
import { ChatPanel } from "./src/components/chat/ChatPanel";
import { FileReview } from "./src/components/inspector/FileReview";
import { SettingsDialog } from "./src/components/SettingsDialog";
import { DeleteTaskDialog } from "./src/components/DeleteTaskDialog";
import { ProjectRemoveDialog } from "./src/components/ProjectRemoveDialog";
import { RoleEditorDialog } from "./src/components/role/RoleEditorDialog";
import { RunsView } from "./src/components/RunsView";
import { MissionView } from "./src/components/mission/MissionView";
import { GitView } from "./src/components/GitView";
import { ExportDialog } from "./src/components/ExportDialog";
import { OnboardingDialog } from "./src/components/OnboardingDialog";
import { ProjectDialog } from "./src/components/project/ProjectDialog";
import { CodeMapView } from "./src/components/CodeMapView";
import { TeamOrgView } from "./src/components/team/TeamOrgView";
import { RightPanelHost } from "./src/components/rightpanel/RightPanelHost";

function App() {
  const state = createAppState();
  const graphPublication = computed(() => {
    const project = state.project();
    const overview = state.projectOverview();
    if (!project || overview?.phase === "unavailable") return null;
    return JSON.stringify([project.id, project.root, overview?.activeProvider ?? "builtin", overview?.revision ?? 0]);
  });
  const pages: Record<NavPage, Page> = {
    chat: { render: () => (
      <View class="flex-1 flex-col" style={{ minHeight: 0, minWidth: 0 }}>
        <If when={state.standaloneMission()}><MissionView state={state} /></If>
        <If when={!state.standaloneMission()}><ChatPanel state={state} /></If>
      </View>
    ) },
    runs: { render: () => <RunsView state={state} /> },
    team: { render: () => <TeamOrgView state={state} />, load: state.loadOrgTeams, reloadOn: state.project },
    git: { render: () => <GitView state={state} />, load: state.loadGitStatus, reloadOn: state.project },
    graph: {
      render: () => <CodeMapView state={state} />,
      load: () => state.loadCodeMap(graphPublication()),
      reloadOn: graphPublication,
    },
  };
  return (
    <View class="flex-1 flex-col bg-background text-foreground" style={{ height: "100%", minHeight: 0 }}>
      <TopBar state={state} />
      <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
        <Sidebar state={state} />
        <PageOutlet active={state.nav} pages={pages} />
        <RightPanelHost state={state} />
      </View>
      <SettingsDialog state={state} />
      <DeleteTaskDialog state={state} />
      <ProjectRemoveDialog state={state} />
      <RoleEditorDialog state={state} />
      <FileReview s={state} />
      <ExportDialog state={state} />
      <OnboardingDialog state={state} />
      <If when={state.projectPanel() !== null}>
        <ProjectDialog state={state} />
      </If>
    </View>
  );
}

mount(() => (
  <Window id="main" titleBar={{ style: "hidden", height: 52 }}>
    <App />
  </Window>
));
