import { api } from "../api";
import { normalizeIconPack, type FileIconPack } from "../lib/fileIcons";

let cached: FileIconPack | null = null;
let pending: Promise<FileIconPack | null> | null = null;

/** Loads the file icon resource pack once per app session (`/file-icons`). */
export function fetchFileIconPack(): Promise<FileIconPack | null> {
  if (cached) return Promise.resolve(cached);
  if (!pending) {
    pending = api("/file-icons")
      .then((raw) => {
        cached = normalizeIconPack(raw);
        return cached;
      })
      .catch(() => null)
      .finally(() => {
        pending = null;
      });
  }
  return pending;
}
