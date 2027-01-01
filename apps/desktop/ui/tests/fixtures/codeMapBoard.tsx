import { mount, setColorScheme, signal, Text, View } from "nsh";
import { Window } from "nsh/desktop";
import type { CodeMapNode, CodeMapResponse } from "../../src/api/generated";
import { CodeMapBoard } from "../../src/components/graph/CodeMapBoard";
import { Btn } from "../../src/ui/primitives";

function node(id: string, layer: number): CodeMapNode {
  return {
    id, layer, kind: "module", label: id, path: "src/" + id,
    summary: "Owns module behavior.\nKeeps dependencies explicit.", summary_source: null,
    file_count: 12, test_file_count: 3, cyclic: false,
    top_files: [], external_deps: [], commands: [],
  };
}

function map(nodes: CodeMapNode[], edges: CodeMapResponse["edges"]): CodeMapResponse {
  return {
    nodes, edges, scope: "", unresolved_imports: 0, truncated: false,
    metadata: { source_snapshot: null, graph_revision: 1, providers: ["local"], freshness: "current", incomplete_reasons: [] },
  };
}

const presentationMap = map([
  node("desktop", 0), node("tools", 0), node("application", 1),
  node("runtime", 1), node("domain", 2), node("protocol", 2),
], [
  { from: "desktop", to: "application", kind: "import", weight: 2 },
  { from: "desktop", to: "application", kind: "bridge", weight: 9 },
  { from: "tools", to: "application", kind: "import", weight: 12 },
  { from: "tools", to: "runtime", kind: "import", weight: 4 },
  { from: "application", to: "domain", kind: "import", weight: 7 },
  { from: "application", to: "protocol", kind: "import", weight: 3 },
  { from: "runtime", to: "protocol", kind: "import", weight: 6 },
]);

const wideMap = map(Array.from({ length: 8 }, (_, i) => node("layer-" + i, i)),
  Array.from({ length: 7 }, (_, i) => ({ from: "layer-" + i, to: "layer-" + (i + 1), kind: "import", weight: 2 })));

function Presentation() {
  const model = signal(presentationMap);
  const selected = signal<string | null>(null);
  const drilled = signal("");
  const dark = signal(false);
  setColorScheme("light");
  return (
    <View class="flex-1 flex-col bg-background" style={{ height: "100%", minHeight: 0 }}>
      <View class="flex-row flex-wrap items-center gap-2 p-3 border-b border-border">
        <Btn testID="fixture-standard" onPress={() => { model.set(presentationMap); selected.set(null); }}><Text>Dependencies</Text></Btn>
        <Btn testID="fixture-wide" onPress={() => { model.set(wideMap); selected.set(null); }}><Text>Eight layers</Text></Btn>
        <Btn testID="fixture-theme" onPress={() => { dark.set(!dark()); setColorScheme(dark() ? "dark" : "light"); }}><Text>Theme</Text></Btn>
        <Text class="text-foreground" testID="fixture-selection">{selected() ?? "No selection"}</Text>
        <Text class="text-foreground" testID="fixture-drilled">{drilled()}</Text>
      </View>
      <CodeMapBoard
        map={model()} busy={false} hasProject={true} selectedId={selected()} focusRequest={null}
        summaryFor={(entry) => entry.summary ?? ""}
        onSelect={(id) => selected.set(id)} onDrill={(path) => drilled.set(path)}
      />
    </View>
  );
}

mount(() => <Window id="main"><Presentation /></Window>);
