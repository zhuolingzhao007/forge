import { Text, View } from "nsh";
import type { AppState } from "../store";
import { Dialog } from "../ui/overlays";
import { Btn, Chip } from "../ui/primitives";
import { OptionRow } from "../ui/choice";
import { t } from "../i18n";

/** Dual-mode removal confirmation: archive (recoverable, keeps history) vs hard delete (removes history). Never touches disk. */
export function ProjectRemoveDialog(props: { state: AppState }) {
  const s = props.state;
  const target = () => s.pendingRemoveProject();
  const close = () => s.cancelRemoveProject();

  return (
    <Dialog
      open={target() !== null}
      role="dialog"
      accessibilityLabel={t("project.removeTitle")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) close();
      }}
      onCancel={close}
    >
      <View class="fixed inset-0" style={{ backgroundColor: "rgba(16,24,40,0.35)" }} onPress={close} />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{ width: 440, maxWidth: "92%", boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)" }}
        >
          <View class="flex-col gap-2 px-4 pt-4 pb-3">
            <View class="flex-row items-center justify-between gap-2">
              <Text class="text-sm text-foreground font-semibold">{t("project.removeTitle")}</Text>
              <If when={target()}>
                <Chip label={target()!.name} />
              </If>
            </View>
            <If when={target()}>
              <Text class="font-mono text-xs text-muted-foreground" style={{ width: "100%" }}>{target()!.root}</Text>
            </If>

            <View class="flex-col gap-1.5 pt-1">
              <OptionRow
                title={t("project.removeArchiveTitle")}
                description={t("project.removeArchiveDesc")}
                selected={s.removeMode() === "archive"}
                disabled={s.removeBusy()}
                testID="project-remove-mode-archive"
                onPress={() => s.setRemoveMode("archive")}
              />
              <OptionRow
                title={t("project.removeDeleteTitle")}
                description={t("project.removeDeleteDesc")}
                selected={s.removeMode() === "delete"}
                disabled={s.removeBusy()}
                testID="project-remove-mode-delete"
                onPress={() => s.setRemoveMode("delete")}
              />
            </View>

            <View class="rounded-[8px] bg-surface-2 px-2.5 py-2">
              <Text class="text-xs text-foreground" style={{ width: "100%" }}>{t("project.removeDiskSafeNote")}</Text>
            </View>
            <If when={s.removeError() !== ""}>
              <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                <Text class="text-xs text-danger" style={{ width: "100%" }}>{s.removeError()}</Text>
              </View>
            </If>
          </View>

          <View class="flex-row items-center justify-end gap-2 border-t border-border px-4 py-3">
            <Btn onPress={close} disabled={s.removeBusy()} testID="project-remove-cancel">
              <Text class="text-xs text-foreground font-medium">{t("action.cancel")}</Text>
            </Btn>
            <Btn
              variant={s.removeMode() === "delete" ? "danger" : "primary"}
              onPress={() => void s.confirmRemoveProject()}
              disabled={s.removeBusy()}
              testID="project-remove-confirm"
            >
              <Text class="text-xs text-primary-foreground font-medium">
                {s.removeBusy()
                  ? s.removeMode() === "delete" ? t("status.deleting") : t("status.workingLabel")
                  : s.removeMode() === "delete"
                    ? t("project.removeConfirmDelete")
                    : t("project.removeConfirmArchive")}
              </Text>
            </Btn>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
