import type { AttachmentMeta, ChatAttachment } from "../types";

export function attachmentMetaOf(att: ChatAttachment): AttachmentMeta {
  return { name: att.name, kind: att.kind, mimeType: att.mimeType, size: att.size };
}

export function attachmentPayloadOf(att: ChatAttachment) {
  return { ...attachmentMetaOf(att), dataBase64: att.dataBase64 };
}
