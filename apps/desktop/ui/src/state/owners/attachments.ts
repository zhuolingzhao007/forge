import { signal } from "nsh";
import type { ChatAttachment } from "../../types";
import { createStateCommands, toPublicState } from "../publicState";

export function createAttachmentState() {
  const attachments = signal<ChatAttachment[]>([]);
  const state = { attachments };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type AttachmentState = ReturnType<typeof createAttachmentState>;
