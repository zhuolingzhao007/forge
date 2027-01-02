import { api } from "../api";
import { t } from "../i18n";
import { normalizeIconPack, type FileIconPack } from "../lib/fileIcons";
import type { StoreCore } from "./core";

let cachedIconPack: FileIconPack | null = null;
let pendingIconPack: Promise<FileIconPack | null> | null = null;

/** Loads the file icon resource pack once per app session (`/file-icons`). */
export function loadFileIconPack(): Promise<FileIconPack | null> {
  if (cachedIconPack) return Promise.resolve(cachedIconPack);
  if (!pendingIconPack) {
    pendingIconPack = api("/file-icons")
      .then((raw) => {
        cachedIconPack = normalizeIconPack(raw);
        return cachedIconPack;
      })
      .catch(() => null)
      .finally(() => {
        pendingIconPack = null;
      });
  }
  return pendingIconPack;
}

/** Project tree loading and the in-app read-only file review overlay. */
export function createFiles(core: StoreCore) {
  const {
    project, inspectorTab, inspectorTabChosen, projectTree, projectTreeBusy, projectTreeError, projectTreeTruncated, treeExpanded,
    reviewPath, reviewTarget, reviewContent, reviewBinary, reviewTruncated, reviewError, reviewLoading, setNotice,
  } = core;
  let treeRequest = 0;
  let fileRequest = 0;

  /** Loads the workspace file list for the project tree tab (lazy, on first switch). */
  const loadProjectTree = async (force = false): Promise<void> => {
    const p = project();
    if (!p) return;
    if (projectTreeBusy()) return;
    if (!force && projectTree() !== null) return;
    const request = ++treeRequest;
    projectTreeBusy.set(true);
    projectTreeError.set("");
    try {
      const res = await api("/project/tree", { projectId: p.id, workspace: p.root });
      if (request !== treeRequest) return;
      projectTree.set(res.files || []);
      projectTreeTruncated.set(!!res.truncated);
    } catch (err) {
      if (request === treeRequest) projectTreeError.set(t("error.loadProjectDirFailed") + String(err));
    } finally {
      if (request === treeRequest) projectTreeBusy.set(false);
    }
  };

  /** Resets the cached tree when the project changes. */
  const resetProjectTree = () => {
    treeRequest += 1;
    projectTreeBusy.set(false);
    projectTree.set(null);
    projectTreeTruncated.set(false);
    projectTreeError.set("");
    treeExpanded.set({});
  };

  const selectInspectorTab = (tab: "overview" | "tree" | "approval") => {
    inspectorTab.set(tab);
    inspectorTabChosen.set(true);
    if (tab === "approval") {
      core.rightPanelClosed.update((m) => ({ ...m, chat: false }));
    }
    if (tab === "tree") void loadProjectTree();
  };

  /** Opens the in-app review overlay for a workspace-relative file and loads its text, optionally jumping to a line. */
  const openFileReview = async (relPath: string, target?: { line: number; endLine?: number }): Promise<void> => {
    const p = project();
    if (!p || !relPath) return;
    const request = ++fileRequest;
    reviewPath.set(relPath);
    reviewTarget.set(target ? { line: Math.max(1, Math.floor(target.line)), endLine: target.endLine } : null);
    reviewContent.set(null);
    reviewBinary.set(false);
    reviewTruncated.set(false);
    reviewError.set("");
    reviewLoading.set(true);
    try {
      const res = await api("/file/content", { projectId: p.id, workspace: p.root, path: relPath });
      if (request !== fileRequest) return;
      reviewBinary.set(!!res.binary);
      reviewTruncated.set(!!res.truncated);
      reviewContent.set(typeof res.content === "string" ? res.content : "");
    } catch (err) {
      if (request !== fileRequest) return;
      reviewError.set(t("error.fileLoadFailed") + String(err));
    } finally {
      if (request === fileRequest) reviewLoading.set(false);
    }
  };

  const closeFileReview = () => {
    fileRequest += 1;
    reviewPath.set(null);
    reviewTarget.set(null);
    reviewContent.set(null);
    reviewError.set("");
    reviewLoading.set(false);
  };

  const openReviewInEditor = async (relPath: string): Promise<void> => {
    const p = project();
    if (!p) return;
    const err = await (async () => {
      try {
        await api("/open_path", { path: p.root.replace(/\/+$/, "") + "/" + relPath.replace(/^\/+/, "") });
        return null;
      } catch (e) {
        return String(e);
      }
    })();
    if (err) setNotice(t("error.openFileFailed") + err);
  };

  return {
    loadProjectTree, resetProjectTree, selectInspectorTab,
    openFileReview, closeFileReview, openReviewInEditor, loadFileIconPack,
  };
}

export type FilesState = ReturnType<typeof createFiles>;
