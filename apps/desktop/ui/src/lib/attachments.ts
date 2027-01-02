import type { AttachmentMeta, ChatAttachment } from "../types";

export const MAX_ATTACHMENT_SIZE_BYTES = 4 * 1024 * 1024;
export const MAX_ATTACHMENT_BYTES = MAX_ATTACHMENT_SIZE_BYTES;

/** Text pasted into the composer becomes a text attachment when it is long or multi-line. */
export function isLargePastedText(text: string): boolean {
  return text.length >= 800 || text.split("\n").length > 12;
}

/** Bounded composer preview: first 2 lines, each capped at 80 chars. */
export function buildTextPreview(text: string): string {
  return text
    .split("\n")
    .slice(0, 2)
    .map((line) => (line.length > 80 ? line.slice(0, 80) + "…" : line))
    .join("\n");
}

export function attachmentMetaOf(att: ChatAttachment): AttachmentMeta {
  return { name: att.name, kind: att.kind, mimeType: att.mimeType, size: att.size };
}

export function attachmentPayloadOf(att: ChatAttachment) {
  return { ...attachmentMetaOf(att), dataBase64: att.dataBase64 };
}
