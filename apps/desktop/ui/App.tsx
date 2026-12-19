import { mount, View } from "nsh";
import { Window } from "nsh/desktop";
import { createAppState } from "./src/store";
import { TopBar } from "./src/components/TopBar";
import { Sidebar } from "./src/components/Sidebar";
import { ChatPanel } from "./src/components/ChatPanel";
import { Inspector } from "./src/components/Inspector";
import { SettingsDialog } from "./src/components/SettingsDialog";

function App() {
  const state = createAppState();
  return (
    <View class="flex-1 flex-col bg-background text-foreground" style={{ height: "100%", minHeight: 0 }}>
      <TopBar state={state} />
      <View class="flex-1 flex-row gap-2.5 p-2.5" style={{ minHeight: 0 }}>
        <Sidebar state={state} />
        <ChatPanel state={state} />
        <Inspector state={state} />
      </View>
      <SettingsDialog state={state} />
    </View>
  );
}

mount(() => (
  <Window id="main">
    <App />
  </Window>
));
