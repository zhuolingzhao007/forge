import { Clipboard, Picker } from "nsh";
import { t } from "../i18n";
import type { Signal } from "nsh";
import type { AttachmentKind, ChatAttachment } from "../types";
import type { StoreCore } from "./core";

const MAX_ATTACHMENTS = 5;
export const MAX_ATTACHMENT_BYTES = 4 * 1024 * 1024;
const MAX_ATTACHMENTS_TOTAL = 8 * 1024 * 1024;
const LARGE_PASTE_CHARS = 800;
const LARGE_PASTE_LINES = 12;
let attachmentSeq = 0;

/** Text pasted into the composer becomes a text attachment when it is long or multi-line. */
export function isLargePastedText(text: string): boolean {
  return text.length >= LARGE_PASTE_CHARS || text.split("\n").length > LARGE_PASTE_LINES;
}

/** Bounded composer preview: first 2 lines, each capped at 80 chars. */
export function buildTextPreview(text: string): string {
  return text
    .split("\n")
    .slice(0, 2)
    .map((line) => (line.length > 80 ? line.slice(0, 80) + "…" : line))
    .join("\n");
}

function isVisionImage(mime: string): boolean {
  return mime.startsWith("image/") && !mime.includes("svg");
}

async function fileToBase64(file: File): Promise<string> {
  return Buffer.from(await file.bytes()).toString("base64");
}

function revokePreview(previewUrl: string | undefined) {
  if (previewUrl && previewUrl.startsWith("blob:")) {
    try {
      URL.revokeObjectURL(previewUrl);
    } catch {
      // the preview is only a convenience; ignore failures
    }
  }
}

export function createAttachments(
  core: StoreCore,
  target: Signal<ChatAttachment[]> = core.attachments,
  guard: () => boolean = core.anyBusy,
) {
  const { setNotice } = core;
  const attachments = target;
  const anyBusy = guard;

  const totalSize = () => attachments().reduce((n, a) => n + a.size, 0);

  const clearAttachments = () => {
    attachments.update((list) => {
      for (const a of list) revokePreview(a.previewUrl);
      return [];
    });
  };

  const removeAttachment = (id: string) => {
    attachments.update((list) => {
      const hit = list.find((a) => a.id === id);
      if (hit) revokePreview(hit.previewUrl);
      return list.filter((a) => a.id !== id);
    });
  };

  type LimitHit = "ok" | "count" | "size" | "total";
  const limitHit = (size: number): LimitHit => {
    if (attachments().length >= MAX_ATTACHMENTS) return "count";
    if (size > MAX_ATTACHMENT_BYTES) return "size";
    if (totalSize() + size > MAX_ATTACHMENTS_TOTAL) return "total";
    return "ok";
  };
  const limitMessage = (hit: Exclude<LimitHit, "ok">, tooLarge: string): string => {
    if (hit === "size") return tooLarge;
    if (hit === "count") return t("composer.maxAttachmentsHint", { n: MAX_ATTACHMENTS });
    return t("chat.attachmentSizeLimit");
  };

  /** Validates limits before reading bytes and again before appending, so overlapping picks/pastes cannot exceed caps. */
  const addPickedFile = async (file: File, rawName: string, mime: string, kind: AttachmentKind): Promise<"ok" | "skip" | "stop"> => {
    const hit = limitHit(file.size);
    if (hit !== "ok") {
      const label = rawName || (kind === "image" ? t("common.image") : t("common.file"));
      setNotice(limitMessage(hit, t("lab.fileTooLargeSkipped", { label })));
      return hit === "size" ? "skip" : "stop";
    }
    const dataBase64 = await fileToBase64(file);
    const lateHit = limitHit(file.size);
    if (lateHit !== "ok") {
      const label = rawName || (kind === "image" ? t("common.image") : t("common.file"));
      setNotice(limitMessage(lateHit, t("lab.fileTooLargeSkipped", { label })));
      return lateHit === "size" ? "skip" : "stop";
    }
    const previewUrl = kind === "image" ? URL.createObjectURL(file) : undefined;
    const id = ++attachmentSeq;
    const name = rawName || (kind === "image" ? `image-${id}.png` : `file-${id}`);
    attachments.update((list) => [
      ...list,
      {
        id: `att-${id}`,
        name,
        kind,
        mimeType: mime,
        size: file.size,
        dataBase64,
        previewUrl,
      },
    ]);
    return "ok";
  };

  const addTextAttachment = (text: string): boolean => {
    const bytes = Buffer.byteLength(text, "utf8");
    const hit = limitHit(bytes);
    if (hit !== "ok") {
      setNotice(limitMessage(hit, t("chat.pasteTooLarge")));
      return false;
    }
    const id = ++attachmentSeq;
    attachments.update((list) => [
      ...list,
      {
        id: `att-${id}`,
        name: `pasted-text-${id}.txt`,
        kind: "file",
        mimeType: "text/plain; charset=utf-8",
        size: bytes,
        dataBase64: Buffer.from(text, "utf8").toString("base64"),
        previewText: buildTextPreview(text),
        textChars: text.length,
        textLines: text.split("\n").length,
      },
    ]);
    return true;
  };

  const addPastedFiles = async (files: File[]) => {
    let added = 0;
    for (const file of files) {
      const mime = file.type || "application/octet-stream";
      const kind: AttachmentKind = isVisionImage(mime) ? "image" : "file";
      const result = await addPickedFile(file, file.name, mime, kind);
      if (result === "stop") break;
      if (result === "ok") added += 1;
    }
    if (added > 0) setNotice(t("chat.attachmentsPasted", { n: added }));
  };

  /** Native paste handler: files/images become attachments; large text becomes a text attachment. */
  const handlePaste = (
    event: { text: string; files: File[]; uris?: string[]; tooLarge?: { name: string; size: number }[] },
    insertText: (text: string) => void,
  ) => {
    const text = event.text || "";
    const files = event.files || [];
    const uris = event.uris || [];
    const tooLarge = event.tooLarge || [];
    if (files.length === 0 && uris.length === 0 && tooLarge.length === 0 && text && !isLargePastedText(text)) {
      insertText(text);
      return;
    }
    if (anyBusy()) {
      setNotice(t("composer.attachmentsDisabledRunning"));
      return;
    }
    if (files.length > 0) {
      void addPastedFiles(files);
      return;
    }
    if (uris.length > 0) {
      setNotice(t("chat.pasteFileUnsupported"));
      return;
    }
    if (tooLarge.length > 0) {
      setNotice(t("chat.fileTooLarge", { name: tooLarge[0].name }));
      return;
    }
    if (text) {
      if (isLargePastedText(text)) {
        if (addTextAttachment(text)) setNotice(t("composer.pastedTextAttached", { n: text.length }));
        return;
      }
      insertText(text);
    }
  };

  const pickFiles = async () => {
    if (anyBusy()) return;
    try {
      const picked = await Picker.pickFiles({ multiple: true, limit: MAX_ATTACHMENTS, maxSize: MAX_ATTACHMENT_BYTES });
      for (const p of picked) {
        if (p.status !== "read" || !p.file) {
          setNotice(t("common.fileTooLargeSkipped", { name: p.name }));
          continue;
        }
        const mime = p.type || "application/octet-stream";
        const kind: AttachmentKind = isVisionImage(mime) ? "image" : "file";
        const result = await addPickedFile(p.file, p.name, mime, kind);
        if (result === "stop") break;
      }
    } catch (err) {
      setNotice(t("error.pickFileFailed") + String(err));
    }
  };

  const pickImages = async () => {
    if (anyBusy()) return;
    try {
      const picked = await Picker.pickImages({ multiple: true, limit: MAX_ATTACHMENTS, maxDimension: 1600, quality: 0.8 });
      for (const img of picked) {
        const file = img.file;
        const result = await addPickedFile(file, file.name, file.type || "image/png", "image");
        if (result === "stop") break;
      }
    } catch (err) {
      setNotice(t("error.pickImageFailed") + String(err));
    }
  };

  const pasteClipboard = async (insertText: (text: string) => void) => {
    if (anyBusy()) return;
    try {
      const img = await Clipboard.readImage();
      if (img) {
        if (attachments().length >= MAX_ATTACHMENTS) {
          setNotice(t("composer.maxAttachmentsHint", { n: MAX_ATTACHMENTS }));
          return;
        }
        const res = await fetch(img.url);
        const bytes = new Uint8Array(await res.arrayBuffer());
        const hit = limitHit(bytes.byteLength);
        if (hit !== "ok") {
          setNotice(limitMessage(hit, t("composer.imageTooLarge")));
          return;
        }
        const mime = res.headers.get("content-type") || "image/png";
        const id = ++attachmentSeq;
        attachments.update((list) => [
          ...list,
          {
            id: `att-${id}`,
            name: `clipboard-${id}.png`,
            kind: "image",
            mimeType: mime,
            size: bytes.byteLength,
            dataBase64: Buffer.from(bytes).toString("base64"),
            previewUrl: img.url,
          },
        ]);
        setNotice(t("chat.clipboardImagePasted"));
        return;
      }
    } catch (err) {
      setNotice(t("error.clipboardImageFailed") + String(err));
      return;
    }
    try {
      const text = await Clipboard.readText();
      if (!text) {
        setNotice(t("chat.clipboardEmpty"));
        return;
      }
      if (isLargePastedText(text)) {
        if (addTextAttachment(text)) setNotice(t("composer.clipboardTextAdded", { n: text.length }));
      } else {
        insertText(text);
      }
    } catch (err) {
      setNotice(t("error.readClipboardFailed") + String(err));
    }
  };

  return { clearAttachments, removeAttachment, pickFiles, pickImages, handlePaste, pasteClipboard };
}
