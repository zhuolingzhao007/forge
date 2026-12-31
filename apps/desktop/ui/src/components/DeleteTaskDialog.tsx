import { Text, View } from "nsh";
import { Dialog } from "../ui/overlays";
import type { AppState } from "../store";
import { Btn } from "../ui/primitives";
import { t } from "../i18n";

/** Confirmation dialog for deleting a conversation task and all its runs. */
export function DeleteTaskDialog(props: { state: AppState }) {
  const s = props.state;
  const task = () => s.pendingDelete();
  const mtask = () => s.pendingDeleteMission();
  const isRunning = () => {
    const st = task() ? task()!.status : mtask()?.status || "";
    return st === "running" || st === "executing" || st === "planning" || st === "exploring" || st === "verifying";
  };
  return (
    <Dialog
      open={task() !== null || mtask() !== null}
      role="dialog"
      accessibilityLabel={t("action.deleteTask")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) { s.cancelDeleteTask(); s.cancelDeleteMission(); }
      }}
      onCancel={() => { s.cancelDeleteTask(); s.cancelDeleteMission(); }}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => { s.cancelDeleteTask(); s.cancelDeleteMission(); }}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{
            width: 420,
            maxWidth: "92%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-col gap-1.5 px-4 pt-4 pb-3">
            <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>{t("action.deleteTask")}</Text>
            <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>
              {task() !== null
                ? t("chat.deleteConfirm", { title: task()!.title, running: isRunning() ? t("mission.stopRunningNote") : "" })
                : t("mission.deleteTaskConfirmDesc", { title: (mtask()?.title || "").slice(0, 60), running: isRunning() ? t("mission.runningTaskStopHint") : "" })}
            </Text>
            <If when={s.deleteError() !== ""}>
              <View class="mt-1 rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                <Text class="text-[12px] text-danger">{s.deleteError()}</Text>
              </View>
            </If>
          </View>
          <View class="flex-row items-center justify-end gap-2 border-t border-border px-4 py-3">
            <Btn onPress={() => { s.cancelDeleteTask(); s.cancelDeleteMission(); }} disabled={s.deleteBusy()} testID="delete-cancel">
              <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{t("action.cancel")}</Text>
            </Btn>
            <Btn variant="danger" onPress={() => { if (task()) void s.confirmDeleteTask(); else void s.confirmDeleteMission(); }} disabled={s.deleteBusy()} testID="delete-confirm">
              <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.deleteBusy() ? t("status.deleting") : t("action.deleteTask")}
              </Text>
            </Btn>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
