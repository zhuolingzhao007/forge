import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { createAppState } from "./src/store";
import { TopBar } from "./src/components/TopBar";
import { Sidebar } from "./src/components/Sidebar";
import { ChatPanel } from "./src/components/chat/ChatPanel";
import { FileReview } from "./src/components/inspector/FileReview";
import { SettingsDialog } from "./src/components/SettingsDialog";
import { DeleteTaskDialog } from "./src/components/DeleteTaskDialog";
import { RunsView } from "./src/components/RunsView";
import { MissionView } from "./src/components/mission/MissionView";
import { VerifyView } from "./src/components/VerifyView";
import { GitView } from "./src/components/GitView";
import { ExportDialog } from "./src/components/ExportDialog";
import { OnboardingDialog } from "./src/components/OnboardingDialog";
import { GraphView } from "./src/components/GraphView";
import { RightPanelHost } from "./src/components/rightpanel/RightPanelHost";

function App() {
  const state = createAppState();
  return (
    <View class="flex-1 flex-col bg-background text-foreground" style={{ height: "100%", minHeight: 0 }}>
      <TopBar state={state} />
      <View class="flex-1 flex-row" style={{ minHeight: 0 }}>
        <Sidebar state={state} />
        <If when={state.nav() === "chat"}><ChatPanel state={state} /></If>
        <If when={state.nav() === "runs"}><RunsView state={state} /></If>
        <If when={state.nav() === "team"}><MissionView state={state} /></If>
        <If when={state.nav() === "verify"}><VerifyView state={state} /></If>
        <If when={state.nav() === "git"}><GitView state={state} /></If>
        <If when={state.nav() === "graph"}><GraphView state={state} /></If>
        <RightPanelHost state={state} />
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
