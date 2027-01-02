import type { AppState } from "../../src/store";

// Checked by nsh check: public state exposes readers and owner commands only.
function checkStateOwnership(app: AppState) {
  app.turns().map((turn) => turn.id);
  app.threadId();
  // @ts-expect-error Only the conversation owner can replace its timeline.
  app.turns.set([]);
  // @ts-expect-error Read models cannot mutate the timeline array.
  app.turns().push(app.turns()[0]);
  // @ts-expect-error Thread changes require a conversation command.
  app.threadId.set("other");
  // @ts-expect-error Run identity changes require a conversation command.
  app.currentRun.set("other");
  // @ts-expect-error Running state cannot be set by a reader.
  app.busy.set(false);
  // @ts-expect-error Live frames enter through the conversation owner.
  app.live.set(null);
  // @ts-expect-error Readers cannot replace the selected run.
  app.selectedRun.set("other");
  // @ts-expect-error A prompt belongs to its conversation turn.
  app.currentPrompt.set("other");
  // @ts-expect-error Queue changes require conversation commands.
  app.followUps.set([]);
  // @ts-expect-error Queue readers cannot append items.
  app.followUps().push(app.followUps()[0]);
  // @ts-expect-error Draft changes go through the chat owner.
  app.draft.set("other");
  // @ts-expect-error Shell visibility changes go through a semantic command.
  app.settingsOpen.set(true);
  // @ts-expect-error Project form visibility is owned by project setup.
  app.projectPanel.set(null);
  // @ts-expect-error Git form state is owned by the git slice.
  app.gitNewBranch.set("other");
  // @ts-expect-error Role editor state is owned by role administration.
  app.roleDraftName.set("other");
  // @ts-expect-error Approval panel state is owned by the approval command.
  app.approvalDetailOpen.set(true);
  // @ts-expect-error Expansion state is owned by the chat view model.
  app.expandedTools.set({});
  // @ts-expect-error Generic state-owner commands stay private to the composition root.
  app.commands;
  // @ts-expect-error Internal approval commands stay private to the composition root.
  app.approval;
  // @ts-expect-error Internal command capabilities are not part of the UI state.
  app.conversation;
  // @ts-expect-error Internal lane coordination is wired only at the composition root.
  app.openAgentConversation;
}
