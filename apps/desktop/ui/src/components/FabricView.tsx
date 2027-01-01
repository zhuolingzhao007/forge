import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, COLOR_MOTION_CLASS, DETAIL_IN } from "../ui/motion";
import { signal, Text, View } from "nsh";
import { Input, Textarea } from "../ui/input";
import { Icon } from "ui-native";
import type { StoreCore } from "../state/core";
import type { FabricState } from "../state/fabric";
import { relativeTime } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";
import { t } from "../i18n";

export function FabricView(props: { state: FabricState & Pick<StoreCore, "notice" | "project"> }) {
  const s = props.state;
  const layerPath = signal("src/notes.md");
  const layerContent = signal("");
  const diff = () => s.layerDiff();
  const selected = () => s.selectedLayerId();
  return (
    <SettingsPage
      title={t("project.virtualLayersTitle")}
      description={t("lab.layerSnapshotSummary", { a: s.layers().length, name: s.project()?.name || t("project.allProjects"), b: s.snapshots().length })}
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn
            variant="pill"
            disabled={s.fabricBusy() || !s.project()}
            onPress={() => void s.captureSnapshot()}
            testID="fabric-capture"
          >
            <Text class="text-[12px]">{t("lab.captureSnapshot")}</Text>
          </Btn>
          <Btn
            variant="primary"
            disabled={s.fabricBusy() || s.snapshots().length === 0}
            onPress={() => void s.forkLayer(s.snapshots()[0].id)}
            testID="fabric-fork"
          >
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.newLayer")}</Text>
          </Btn>
          <Btn variant="pill" disabled={s.fabricBusy()} onPress={() => void s.loadFabric()} testID="fabric-refresh">
            <Icon name="refresh-cw" size={13} />
            <Text class="text-[12px]">{t("action.refresh")}</Text>
          </Btn>
        </View>
        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>{t("graph.logicalLayers")}</Text>
          <If when={s.layers().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              {t("git.noVirtualLayersHint")}
            </Text>
          </If>
          <Each of={s.layers()} key={(l) => l.id}>
            {(layer, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><View
                class={
                  "flex-row items-center gap-3 rounded-[10px] border px-3.5 py-3 " + COLOR_MOTION_CLASS + " " +
                  (selected() === layer().id ? "border-accent bg-accent-weak" : "border-border bg-surface")
                }
              >
                <View
                  role="button"
                  testID={"fabric-layer-" + layer().id}
                  accessibilityLabel={"layer " + layer().id}
                  onPress={() => void s.selectLayer(layer().id)}
                  class="flex-1 flex-row items-center gap-3 min-w-0"
                >
                  <View class="flex-col gap-1 flex-1">
                    <View class="flex-row items-center gap-2">
                      <Chip label={layer().status} tone={layer().status === "active" ? "success" : "default"} />
                      <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                        {layer().id.slice(0, 8)} · rev {layer().revision}
                      </Text>
                      <Text class="text-[11px] text-faint">{t("git.fileChangesCount", { n: Object.keys(layer().overlay || {}).length })}</Text>
                    </View>
                    <Text class="text-[11.5px] text-muted-foreground truncate">
                      {t("lab.baseSnapshotInfo", { id: layer().base_snapshot.slice(0, 8), time: relativeTime(layer().updated_at) })}
                    </Text>
                  </View>
                </View>
                <Btn
                  variant="pill"
                  disabled={s.fabricBusy()}
                  onPress={() => void s.materializeLayer(layer().id)}
                  testID={"materialize-" + layer().id}
                >
                  <Text class="text-[12px]">{t("action.materialize")}</Text>
                </Btn>
              </View></EntryView>
            )}
          </Each>
        </View>

        <If when={!!diff()}>
          <EntryView preset={DETAIL_IN} class="flex-col"><SwitchView identity={selected() || "none"} preset={DETAIL_IN} testID="fabric-detail-motion" class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
            <View class="flex-row items-center gap-2">
              <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{t("lab.layerDiff")}</Text>
              <Chip label={t("git.changeCount", { n: (diff()!.diff.changes || []).length })} tone="accent" />
              <View style={{ flex: 1 }} />
              <Text class="text-[11px] text-faint">fingerprint {diff()!.diff.fingerprint.slice(0, 12)}</Text>
            </View>
            <If when={(diff()!.diff.changes || []).length === 0}>
              <Text class="text-[12px] text-muted-foreground">{t("git.noLayerChanges")}</Text>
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
            <View class="flex-col gap-2 border-t border-border pt-2">
              <Text class="text-[11.5px] text-muted-foreground">{t("project.writeLayerHint")}</Text>
              <View class="flex-row gap-2">
                <Input
                  value={layerPath()}
                  onChange={(e) => layerPath.set(e.value)}
                  placeholder={t("project.relativePathPlaceholder")}
                  accessibilityLabel={t("project.layerFilePath")}
                  testID="fabric-layer-path"
                  style={{ height: 32, flex: 1 }}
                />
                <Btn
                  variant="primary"
                  disabled={s.fabricBusy() || layerPath().trim() === "" || layerContent() === ""}
                  onPress={() => {
                    const layer = diff()?.layer;
                    if (layer && layer.id === selected()) void s.writeLayerFile(layer.id, layerPath(), layerContent());
                  }}
                  testID="fabric-layer-write"
                >
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("project.writeLayer")}</Text>
                </Btn>
              </View>
              <Textarea
                value={layerContent()}
                onChange={(e) => layerContent.set(e.value)}
                placeholder={t("common.fileContentsPlaceholder")}
                accessibilityLabel={t("project.layerFileContent")}
                testID="fabric-layer-content"
                style={{ minHeight: 54, maxHeight: 140, paddingVertical: 8 }}
              />
            </View>
          </SwitchView></EntryView>
        </If>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>{t("project.snapshotsTitle")}</Text>
          <If when={s.snapshots().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              {s.project() ? t("lab.noSnapshotsDesc") : t("error.selectProjectFirst")}
            </Text>
          </If>
          <Each of={s.snapshots()} key={(snap) => snap.id}>
            {(snap, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={snap().source} />
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{snap().id.slice(0, 8)}</Text>
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                  {t("git.treeFileCount", { tree: snap().root_tree.slice(0, 8), n: snap().metadata?.file_count ?? "-" })}
                </Text>
                <Text class="text-[11px] text-faint">{relativeTime(snap().created_at)}</Text>
              </EntryView>
            )}
          </Each>
        </View>
      </View>
    </SettingsPage>
  );
}
