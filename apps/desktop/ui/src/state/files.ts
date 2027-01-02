import { api } from "../api";
import { t } from "../i18n";
import { normalizeIconPack, type FileIconPack } from "../lib/fileIcons";
import type { StoreCommands, StoreCore } from "./core";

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

type FilesContext = Pick<StoreCore,
  "project" | "projectTree" | "projectTreeBusy" | "setNotice" |
  "setRightPanelOpen" | "setTreeExpanded"
> & {
  commands: Pick<StoreCommands,
    "projectTree" | "projectTreeBusy" | "projectTreeError" | "projectTreeTruncated" |
    "inspectorTab" | "inspectorTabChosen" |
    "reviewPath" | "reviewTarget" | "reviewContent" | "reviewBinary" | "reviewTruncated" |
    "reviewError" | "reviewLoading"
  >;
};

/** Project tree loading and the in-app read-only file review overlay. */
export function createFiles(core: FilesContext) {
  const { project, projectTree, projectTreeBusy, setNotice } = core;
  const commands = core.commands;
  let treeRequest = 0;
  let fileRequest = 0;

  /** Loads the workspace file list for the project tree tab (lazy, on first switch). */
  const loadProjectTree = async (force = false): Promise<void> => {
    const p = project();
    if (!p) return;
    if (projectTreeBusy()) return;
    if (!force && projectTree() !== null) return;
    const request = ++treeRequest;
    commands.projectTreeBusy.set(true);
    commands.projectTreeError.set("");
    try {
      const res = await api("/project/tree", { projectId: p.id, workspace: p.root });
      if (request !== treeRequest) return;
      commands.projectTree.set(res.files || []);
      commands.projectTreeTruncated.set(!!res.truncated);
    } catch (err) {
      if (request === treeRequest) commands.projectTreeError.set(t("error.loadProjectDirFailed") + String(err));
    } finally {
      if (request === treeRequest) commands.projectTreeBusy.set(false);
    }
  };

  /** Resets the cached tree when the project changes. */
  const resetProjectTree = () => {
    treeRequest += 1;
    commands.projectTreeBusy.set(false);
    commands.projectTree.set(null);
    commands.projectTreeTruncated.set(false);
    commands.projectTreeError.set("");
    core.setTreeExpanded({});
  };

  const selectInspectorTab = (tab: "overview" | "tree" | "approval") => {
    commands.inspectorTab.set(tab);
    commands.inspectorTabChosen.set(true);
    if (tab === "approval") {
      core.setRightPanelOpen("chat", true);
    }
    if (tab === "tree") void loadProjectTree();
  };

  /** Opens the in-app review overlay for a workspace-relative file and loads its text, optionally jumping to a line. */
  const openFileReview = async (relPath: string, target?: { line: number; endLine?: number }): Promise<void> => {
    const p = project();
    if (!p || !relPath) return;
    const request = ++fileRequest;
    commands.reviewPath.set(relPath);
    commands.reviewTarget.set(target ? { line: Math.max(1, Math.floor(target.line)), endLine: target.endLine } : null);
    commands.reviewContent.set(null);
    commands.reviewBinary.set(false);
    commands.reviewTruncated.set(false);
    commands.reviewError.set("");
    commands.reviewLoading.set(true);
    try {
      const res = await api("/file/content", { projectId: p.id, workspace: p.root, path: relPath });
      if (request !== fileRequest) return;
      commands.reviewBinary.set(!!res.binary);
      commands.reviewTruncated.set(!!res.truncated);
      commands.reviewContent.set(typeof res.content === "string" ? res.content : "");
    } catch (err) {
      if (request !== fileRequest) return;
      commands.reviewError.set(t("error.fileLoadFailed") + String(err));
    } finally {
      if (request === fileRequest) commands.reviewLoading.set(false);
    }
  };

  const closeFileReview = () => {
    fileRequest += 1;
    commands.reviewPath.set(null);
    commands.reviewTarget.set(null);
    commands.reviewContent.set(null);
    commands.reviewError.set("");
    commands.reviewLoading.set(false);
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
