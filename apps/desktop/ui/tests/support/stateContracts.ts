import type { StoreCore } from "../../src/state/core";
import type { AppState } from "../../src/store";

// Checked by nsh check: read models cannot expose conversation mutation.
function checkStateOwnership(core: StoreCore, app: AppState) {
  core.turns().map((turn) => turn.id);
  core.threadId();
  // @ts-expect-error Only the conversation owner can replace its timeline.
  core.turns.set([]);
  // @ts-expect-error Read models cannot mutate the timeline array.
  core.turns().push(core.turns()[0]);
  // @ts-expect-error Thread changes require a conversation command.
  core.threadId.set("other");
  // @ts-expect-error Run identity changes require a conversation command.
  core.currentRun.set("other");
  // @ts-expect-error Running state cannot be set by a reader.
  core.busy.set(false);
  // @ts-expect-error Live frames enter through the conversation owner.
  core.live.set(null);
  // @ts-expect-error Readers cannot replace the selected run.
  core.selectedRun.set("other");
  // @ts-expect-error A prompt belongs to its conversation turn.
  core.currentPrompt.set("other");
  // @ts-expect-error Queue changes require conversation commands.
  core.followUps.set([]);
  // @ts-expect-error Queue readers cannot append items.
  core.followUps().push(core.followUps()[0]);
  // @ts-expect-error Internal command capabilities are not part of the UI state.
  app.conversation;
  // @ts-expect-error Internal lane coordination is wired only at the composition root.
  app.openAgentConversation;
}
