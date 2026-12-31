import { keymap, signal, Text, View } from "nsh";
import { formatBytes } from "../../lib/settings";
import type { AppState } from "../../store";
import { projectPathLabel } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { Icon } from "ui-native";
import { GroupSection, InlineAlert, PathRow, SettingRow, SettingsPage, ShortcutRow } from "./parts";
import { t } from "../../i18n";

export function DataTab(props: { s: AppState }) {
  const s = props.s;
  const openErr = signal("");

  const openFolder = async (path: string) => {
    openErr.set("");
    const err = await s.openPath(path);
    if (err) openErr.set(t("error.openFailed", { err }));
  };

  const totalDirBadge = () => {
    const si = s.systemInfo();
    if (!si) return "";
    const dirs = si.dirSizes || {};
    const sum = Object.values(dirs).reduce((a, b) => a + (Number(b) || 0), 0) + (Number(si.dbBytes) || 0);
    return formatBytes(sum);
  };

  const dbBadgeNote = () => {
    const si = s.systemInfo();
    if (!si) return undefined;
    return t("settings.storageTotalHint", { size: formatBytes(Number(si.dbBytes) || 0) });
  };

  const diagRows = () => {
    const si = s.systemInfo();
    const provCount = si ? Number(si.providerCount || 0) : s.providers().length;
    const okProvCount = si ? Number(si.configuredProviderCount || 0) : s.providers().filter((p) => p.configured).length;
    const modelErr = s.modelConfigError() || si?.modelConfigError || null;
    return [
      {
        name: t("common.backendDatabase"),
        detail: s.backendOk() ? t("status.connected") : t("status.backendDisconnected"),
        ok: s.backendOk(),
        warnOnly: false,
        chip: s.backendOk() ? t("status.ok") : t("status.offline"),
      },
      {
        name: t("settings.piRuntime"),
        detail: !si ? t("status.checkingLoading") : si.piRuntimeOk ? t("evolution.mainJsBuilt") : t("error.distMainMissing"),
        ok: !!si?.piRuntimeOk,
        warnOnly: false,
        chip: !si ? t("status.reading") : si.piRuntimeOk ? t("status.ok") : t("status.notBuilt"),
      },
      {
        name: t("settings.nodeRuntime"),
        detail: !si ? t("status.checkingLoading") : si.nodeDetail || (si.nodeOk ? t("status.availableLabel") : t("settings.nodeNotFound")),
        ok: !!si?.nodeOk,
        warnOnly: false,
        chip: !si ? t("status.reading") : si.nodeOk ? t("status.ok") : t("common.notFound"),
      },
      {
        name: t("settings.modelsCredentials"),
        detail: modelErr ? t("error.modelConfigReadFailed") : t("settings.models.providerCredSummary", { provCount, okProvCount }),
        ok: !modelErr,
        warnOnly: false,
        chip: modelErr ? t("status.actionNeeded") : t("status.ok"),
      },
      {
        name: t("settings.layerfsIsolation"),
        detail: !si ? t("status.checkingLoading") : si.layerfsDetail || (si.layerfsOk ? t("status.layerfsFound") : t("error.layerfsNotFound")),
        ok: !!si?.layerfsOk,
        warnOnly: true,
        chip: !si ? t("status.reading") : si.layerfsOk ? t("status.ok") : t("common.notFound"),
      },
    ];
  };

  const settingsShortcutKeys = () => {
    try {
      const label = keymap.label("mod+,");
      return label ? [label] : ["⌘,"];
    } catch {
      return ["Ctrl", ","];
    }
  };

  return (
    <SettingsPage
      title={t("settings.dataDiagnostics")}
      description={t("settings.storageRuntimeDesc")}
    >
      <GroupSection title={t("settings.storageLocations")} icon="hard-drive" footnote={dbBadgeNote()}>
        <PathRow
          label={t("settings.dataDirectory")}
          path={() => s.systemInfo()?.dataDir || s.dataDir()}
          badge={totalDirBadge}
          onOpen={() => void openFolder(s.systemInfo()?.dataDir || s.dataDir())}
          openTestID="settings-open-data"
        />
        <View class="border-t border-border">
          <PathRow
            label={t("settings.piConfigDir")}
            path={() => s.systemInfo()?.piDir || s.piDir()}
            onOpen={() => void openFolder(s.systemInfo()?.piDir || s.piDir())}
          />
        </View>
        <View class="border-t border-border">
          <PathRow
            label={t("project.currentDirectory")}
            path={() => projectPathLabel(s.project()?.root || "")}
            onOpen={s.project() && s.projectOverview()?.phase !== "unavailable" ? () => void openFolder(s.project()!.root) : undefined}
            openTestID="settings-open-project"
          />
        </View>
        <View class="border-t border-border">
          <PathRow
            label={t("settings.uiSettingsFile")}
            path={() => s.systemInfo()?.uiSettingsPath || ((s.dataDir() || "~/.forge") + "/ui-settings.json")}
            onOpen={() => void openFolder(s.systemInfo()?.uiSettingsPath || ((s.dataDir() || "") + "/ui-settings.json"))}
            openLabel={t("action.openInDefaultEditor")}
            openTestID="settings-open-settings-file"
          />
        </View>
      </GroupSection>
      <If when={openErr() !== ""}>
        <InlineAlert tone="danger" text={openErr()} onDismiss={() => openErr.set("")} />
      </If>

      <GroupSection
        title={t("settings.runtimeDiagnostics")}
        icon="circle-check"
        action={
          <View class="flex-row items-center gap-2">
            <Text class="text-[11.5px] text-faint">{s.systemInfoBusy() ? t("status.checkingLabel") : s.systemInfo() ? t("status.localCheckComplete") : t("status.notCheckedYet")}</Text>
            <Btn variant="pill" disabled={s.systemInfoBusy()} onPress={() => void s.loadSystemInfo()} testID="settings-refresh-diag">
              <Icon name="refresh-cw" size={12} />
              <Text class="text-[11.5px] text-foreground">{t("action.recheck")}</Text>
            </Btn>
          </View>
        }
      >
        <View class="flex-row items-center gap-2 px-3.5 py-2.5 bg-surface-2">
          <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>Forge Desktop</Text>
          <Chip label={`v${s.appVersion() || "0.1.0"}`} />
          <Text class="text-[11.5px] text-muted-foreground">{t("mission.piNodeRuntime")}</Text>
        </View>
        <Each of={diagRows()} key={(r) => r.name}>
          {(r) => (
            <View class="flex-row items-center gap-2.5 px-3.5 py-2.5 border-t border-border" style={{ minHeight: 44 }}>
              <View class={r().ok ? "text-success" : "text-warning"} style={{ flexShrink: 0 }}>
                <Icon name={r().ok ? "circle-check" : "circle-alert"} size={14} />
              </View>
              <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550, flexShrink: 0 }}>{r().name}</Text>
              <Text class="text-[12px] text-muted-foreground flex-1 truncate" style={{ minWidth: 0 }}>{r().detail}</Text>
              <Chip label={r().chip} tone={r().ok ? "success" : r().warnOnly ? "warning" : "danger"} />
            </View>
          )}
        </Each>
      </GroupSection>
      <If when={s.systemInfoError() !== ""}>
        <InlineAlert tone="danger" text={s.systemInfoError()}>
          <Btn variant="pill" style={{ height: 26 }} onPress={() => void s.loadSystemInfo()} testID="settings-diag-retry">
            <Text class="text-[11.5px] text-foreground">{t("action.retryCheck")}</Text>
          </Btn>
        </InlineAlert>
      </If>
      <If when={!!(s.modelConfigError() || s.systemInfo()?.modelConfigError)}>
        <InlineAlert
          tone="danger"
          text={t("error.modelConfig", { err: s.modelConfigError() || s.systemInfo()?.modelConfigError || "" })}
        >
          <Btn variant="pill" style={{ height: 26 }} onPress={() => void openFolder(s.piDir())} testID="settings-diag-open-pi">
            <Text class="text-[11.5px] text-foreground">{t("action.openPiConfigDir")}</Text>
          </Btn>
        </InlineAlert>
      </If>

      <GroupSection title={t("settings.keyboardShortcuts")} icon="terminal">
        <ShortcutRow label={t("action.openSettings")} keys={settingsShortcutKeys()} />
        <ShortcutRow label={t("action.sendMessage")} keys={["Enter"]} divided />
        <ShortcutRow label={t("settings.composerNewline")} keys={["Shift", "Enter"]} divided />
        <ShortcutRow label={t("composer.cycleSuggestionsHint")} keys={["↑", "↓"]} divided />
        <ShortcutRow label={t("action.insertSelectedCandidate")} keys={["Tab"]} divided />
        <ShortcutRow label={t("action.closeDialogOrPanel")} keys={["Esc"]} divided />
      </GroupSection>
    </SettingsPage>
  );
}
