import { Scroll, Text, View } from "nsh";
import { Dialog } from "../ui/overlays";
import type { AppState } from "../store";
import { CopyButton } from "../ui/copy";
import { Btn } from "../ui/primitives";
import { t } from "../i18n";

/** Export a task as Markdown or JSON with copy and save-to-data-dir actions. */
export function ExportDialog(props: { state: AppState }) {
  const s = props.state;
  const data = () => s.exportData();
  const format = () => data()?.format || "markdown";
  return (
    <Dialog
      open={s.exportOpen()}
      role="dialog"
      accessibilityLabel={t("action.exportTask")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) s.closeExport();
      }}
      onCancel={() => s.closeExport()}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => s.closeExport()}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{
            width: 720,
            maxWidth: "94%",
            height: 520,
            maxHeight: "86%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center gap-2 border-b border-border px-4 py-3" style={{ flexShrink: 0 }}>
            <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>{t("action.exportTask")}</Text>
            <Text class="text-[11px] text-faint flex-1 truncate">{data()?.filename || ""}</Text>
            <View class="flex-row items-center gap-1">
              <Btn
                variant="pill"
                active={format() === "markdown"}
                onPress={() => void s.setExportFormat("markdown")}
                testID="export-format-markdown"
              >
                <Text class="text-[11.5px] text-foreground">Markdown</Text>
              </Btn>
              <Btn
                variant="pill"
                active={format() === "json"}
                onPress={() => void s.setExportFormat("json")}
                testID="export-format-json"
              >
                <Text class="text-[11.5px] text-foreground">JSON</Text>
              </Btn>
            </View>
            <Btn onPress={() => s.closeExport()} testID="export-close">
              <Text class="text-[12px] text-foreground">{t("common.close")}</Text>
            </Btn>
          </View>
          <View class="flex-row items-center gap-2 border-b border-border bg-surface-2 px-4 py-2" style={{ flexShrink: 0 }}>
            <If when={!!data()}>
              <CopyButton text={() => data()?.content || ""} label={t("action.copyContent")} testID="export-copy" />
              <Btn
                variant="pill"
                disabled={s.exportBusy()}
                onPress={() => void s.saveExport()}
                testID="export-save"
              >
                <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                  {s.exportBusy() ? t("status.savingLabel") : t("skills.saveToDataDir")}
                </Text>
              </Btn>
              <If when={!!data()?.path}>
                <Text class="font-mono text-[10.5px] text-faint flex-1 truncate">{data()?.path || ""}</Text>
              </If>
            </If>
          </View>
          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <View class="p-4">
              <If when={s.exportBusy() && !data()}>
                <Text class="text-[12px] text-muted-foreground">{t("common.generatingExport")}</Text>
              </If>
              <If when={!!data()}>
                <View selectable={true}>
                  <Text class="font-mono text-[11px] text-foreground" style={{ lineHeight: 17 }}>
                    {data()?.content || ""}
                  </Text>
                </View>
              </If>
            </View>
          </Scroll>
        </View>
      </View>
    </Dialog>
  );
}
