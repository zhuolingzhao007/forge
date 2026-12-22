import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { createAppState } from "./src/store";
import { TopBar } from "./src/components/TopBar";
import { Sidebar } from "./src/components/Sidebar";
import { ChatPanel } from "./src/components/chat/ChatPanel";
import { Inspector } from "./src/components/inspector/Inspector";
import { FileReview } from "./src/components/inspector/FileReview";
import { SettingsDialog } from "./src/components/SettingsDialog";
import { DeleteTaskDialog } from "./src/components/DeleteTaskDialog";
import { RunsView } from "./src/components/RunsView";
import { TeamView } from "./src/components/team/TeamView";
import { VerifyView } from "./src/components/VerifyView";
import { KnowledgeView } from "./src/components/KnowledgeView";
import { FabricView } from "./src/components/FabricView";
import { GitView } from "./src/components/GitView";
import { SkillsView } from "./src/components/SkillsView";
import { CostView } from "./src/components/CostView";
import { ExportDialog } from "./src/components/ExportDialog";
import { OnboardingDialog } from "./src/components/OnboardingDialog";
import { GraphView } from "./src/components/GraphView";
import { EvolutionView } from "./src/components/EvolutionView";
import { LabView } from "./src/components/LabView";

function App() {
  const state = createAppState();
  return (
    <View class="flex-1 flex-col bg-background text-foreground" style={{ height: "100%", minHeight: 0 }}>
      <TopBar state={state} />
      <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
        <Sidebar state={state} />
        <If when={state.nav() === "chat"}><ChatPanel state={state} /></If>
        <If when={state.nav() === "runs"}><RunsView state={state} /></If>
        <If when={state.nav() === "team"}><TeamView state={state} /></If>
        <If when={state.nav() === "verify"}><VerifyView state={state} /></If>
        <If when={state.nav() === "knowledge"}><KnowledgeView state={state} /></If>
        <If when={state.nav() === "fabric"}><FabricView state={state} /></If>
        <If when={state.nav() === "git"}><GitView state={state} /></If>
        <If when={state.nav() === "skills"}><SkillsView state={state} /></If>
        <If when={state.nav() === "cost"}><CostView state={state} /></If>
        <If when={state.nav() === "graph"}><GraphView state={state} /></If>
        <If when={state.nav() === "evolution"}><EvolutionView state={state} /></If>
        <If when={state.nav() === "lab"}><LabView state={state} /></If>
        <If when={state.inspectorOpen()}><Inspector state={state} /></If>
      </View>
      <SettingsDialog state={state} />
      <DeleteTaskDialog state={state} />
      <FileReview s={state} />
      <ExportDialog state={state} />
      <OnboardingDialog state={state} />
    </View>
  );
}

mount(() => (
  <Window id="main" titleBar={{ style: "hidden", height: 52 }}>
    <App />
  </Window>
));
