import { Clipboard, Picker } from "nsh";
import type { AttachmentKind, ChatAttachment } from "../types";
import type { StoreCore } from "./core";

const MAX_ATTACHMENTS = 5;
const MAX_ATTACHMENT_BYTES = 4 * 1024 * 1024;
const MAX_ATTACHMENTS_TOTAL = 8 * 1024 * 1024;
let attachmentSeq = 0;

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

export function createAttachments(core: StoreCore) {
  const { attachments, setNotice, anyBusy } = core;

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
    if (hit === "count") return `最多添加 ${MAX_ATTACHMENTS} 个附件`;
    return "附件总大小不能超过 8 MB";
  };

  /** Reads the file and validates limits synchronously before appending, so overlapping picks cannot exceed caps. */
  const addPickedFile = async (file: File, rawName: string, mime: string, kind: AttachmentKind): Promise<"ok" | "skip" | "stop"> => {
    const dataBase64 = await fileToBase64(file);
    const hit = limitHit(file.size);
    if (hit !== "ok") {
      const label = rawName || (kind === "image" ? "图片" : "文件");
      setNotice(limitMessage(hit, `${label} 超过 4 MB，已跳过`));
      return hit === "size" ? "skip" : "stop";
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

  const pickFiles = async () => {
    if (anyBusy()) return;
    try {
      const picked = await Picker.pickFiles({ multiple: true, limit: MAX_ATTACHMENTS, maxSize: MAX_ATTACHMENT_BYTES });
      for (const p of picked) {
        if (p.status !== "read" || !p.file) {
          setNotice(`${p.name} 过大（超过 4 MB），已跳过`);
          continue;
        }
        const mime = p.type || "application/octet-stream";
        const kind: AttachmentKind = isVisionImage(mime) ? "image" : "file";
        const result = await addPickedFile(p.file, p.name, mime, kind);
        if (result === "stop") break;
      }
    } catch (err) {
      setNotice("选择文件失败: " + String(err));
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
      setNotice("选择图片失败: " + String(err));
    }
  };

  const pasteImage = async () => {
    if (anyBusy()) return;
    try {
      const img = await Clipboard.readImage();
      if (!img) {
        setNotice("剪贴板里没有图片");
        return;
      }
      if (attachments().length >= MAX_ATTACHMENTS) {
        setNotice(`最多添加 ${MAX_ATTACHMENTS} 个附件`);
        return;
      }
      const res = await fetch(img.url);
      const bytes = new Uint8Array(await res.arrayBuffer());
      const hit = limitHit(bytes.byteLength);
      if (hit !== "ok") {
        setNotice(limitMessage(hit, "剪贴板图片超过 4 MB，无法添加"));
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
    } catch (err) {
      setNotice("读取剪贴板图片失败: " + String(err));
    }
  };

  return { clearAttachments, removeAttachment, pickFiles, pickImages, pasteImage };
}
