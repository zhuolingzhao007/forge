import { Text, View } from "nsh";
import { Dialog } from "nsh/base";
import type { AppState } from "../store";
import { Btn } from "../ui/primitives";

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
      animation="fade"
      role="dialog"
      accessibilityLabel="删除任务"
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
            <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>删除任务</Text>
            <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>
              {task() !== null
                ? `将删除「${task()!.title}」的全部对话记录、运行记录与会话文件${isRunning() ? "（正在执行的任务会先自动停止）" : ""}，无法恢复。`
                : `将删除团队任务「${(mtask()?.title || "").slice(0, 60)}」的全部执行记录、事件与会话文件（不删除工作目录里已生成的文件）${isRunning() ? "；正在执行的任务会先自动停止" : ""}，无法恢复。`}
            </Text>
            <If when={s.deleteError() !== ""}>
              <View class="mt-1 rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                <Text class="text-[12px] text-danger">{s.deleteError()}</Text>
              </View>
            </If>
          </View>
          <View class="flex-row items-center justify-end gap-2 border-t border-border px-4 py-3">
            <Btn onPress={() => { s.cancelDeleteTask(); s.cancelDeleteMission(); }} disabled={s.deleteBusy()} testID="delete-cancel">
              <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>取消</Text>
            </Btn>
            <Btn variant="danger" onPress={() => { if (task()) void s.confirmDeleteTask(); else void s.confirmDeleteMission(); }} disabled={s.deleteBusy()} testID="delete-confirm">
              <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.deleteBusy() ? "删除中…" : "删除任务"}
              </Text>
            </Btn>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
