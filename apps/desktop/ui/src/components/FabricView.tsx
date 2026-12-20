import { effect, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { relativeTime } from "../ui/format";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Btn, Chip } from "../ui/primitives";

export function FabricView(props: { state: AppState }) {
  const s = props.state;
  effect(() => {
    if (s.nav() === "fabric") {
      const pid = s.project() ? s.project()!.id : "";
      pid;
      void s.loadFabric();
    }
  });
  const diff = () => s.layerDiff();
  const selected = () => s.selectedLayerId();
  return (
    <PageView>
      <PageHeader title="工作区" sub={`${s.layers().length} 个层 · ${s.snapshots().length} 个快照`}>
        <View style={{ flex: 1 }} />
        <Btn variant="pill" onPress={() => void s.loadFabric()} testID="fabric-refresh">
          <Icon name="refresh-cw" size={13} />
          <Text class="text-[12px]">刷新</Text>
        </Btn>
      </PageHeader>
      <PageScroll maxWidth={900} gap={14}>
        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>逻辑工作层 (Layers)</Text>
          <If when={s.layers().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              还没有虚拟层。通过 `forge fabric layer fork &lt;snapshot-id&gt;` 创建工作层后，可在这里查看差异并物化。
            </Text>
          </If>
          <Each of={s.layers()} key={(l) => l.id}>
            {(layer) => (
              <View
                class={
                  "flex-row items-center gap-3 rounded-[10px] border px-3.5 py-3 transition duration-150 " +
                  (selected() === layer().id ? "border-accent bg-accent-weak" : "border-border bg-surface")
                }
                role="button"
                accessibilityLabel={"layer " + layer().id}
                onPress={() => void s.selectLayer(layer().id)}
              >
                <View class="flex-col gap-1 flex-1">
                  <View class="flex-row items-center gap-2">
                    <Chip label={layer().status} tone={layer().status === "active" ? "success" : "default"} />
                    <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                      {layer().id.slice(0, 8)} · rev {layer().revision}
                    </Text>
                    <Text class="text-[11px] text-faint">{Object.keys(layer().overlay || {}).length} 个文件改动</Text>
                  </View>
                  <Text class="text-[11.5px] text-muted-foreground truncate">
                    基础快照 {layer().base_snapshot.slice(0, 8)} · 更新 {relativeTime(layer().updated_at)}
                  </Text>
                </View>
                <Btn
                  variant="pill"
                  disabled={s.fabricBusy()}
                  onPress={() => void s.materializeLayer(layer().id)}
                  testID={"materialize-" + layer().id}
                >
                  <Text class="text-[12px]">物化</Text>
                </Btn>
              </View>
            )}
          </Each>
        </View>

        <If when={!!diff()}>
          <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
            <View class="flex-row items-center gap-2">
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>层差异</Text>
              <Chip label={(diff()!.diff.changes || []).length + " 个变更"} tone="accent" />
              <View style={{ flex: 1 }} />
              <Text class="text-[11px] text-faint">fingerprint {diff()!.diff.fingerprint.slice(0, 12)}</Text>
            </View>
            <If when={(diff()!.diff.changes || []).length === 0}>
              <Text class="text-[12px] text-muted-foreground">该层相对基础快照没有文件改动。</Text>
            </If>
            <Each of={diff()!.diff.changes || []} key={(c) => c.path}>
              {(change) => (
                <View class="flex-row items-center gap-2">
                  <Chip
                    label={change().kind}
                    tone={change().kind === "created" ? "success" : change().kind === "deleted" ? "danger" : "warning"}
                  />
                  <Text class="text-[12.5px] text-foreground flex-1 truncate">{change().path}</Text>
                  <Text class="text-[11px] text-faint">
                    {change().after_size !== null && change().after_size !== undefined ? change().after_size + " B" : ""}
                  </Text>
                </View>
              )}
            </Each>
          </View>
        </If>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>项目快照 (Snapshots)</Text>
          <If when={s.snapshots().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有快照。运行 `forge fabric capture --workspace DIR` 抓取当前工作树。</Text>
          </If>
          <Each of={s.snapshots()} key={(snap) => snap.id}>
            {(snap) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={snap().source} />
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{snap().id.slice(0, 8)}</Text>
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                  tree {snap().root_tree.slice(0, 8)} · {snap().metadata?.file_count ?? "-"} 文件
                </Text>
                <Text class="text-[11px] text-faint">{relativeTime(snap().created_at)}</Text>
              </View>
            )}
          </Each>
        </View>
      </PageScroll>
    </PageView>
  );
}
