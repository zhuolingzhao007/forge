import { api } from "../api";
import type { StoreCore } from "./core";

/** Project tree loading and the in-app read-only file review overlay. */
export function createFiles(core: StoreCore) {
  const {
    project, inspectorTab, inspectorTabChosen, projectTree, projectTreeBusy, projectTreeError, projectTreeTruncated, treeExpanded,
    reviewPath, reviewContent, reviewBinary, reviewTruncated, reviewError, reviewLoading, setNotice,
  } = core;

  /** Loads the workspace file list for the project tree tab (lazy, on first switch). */
  const loadProjectTree = async (force = false): Promise<void> => {
    const p = project();
    if (!p) return;
    if (projectTreeBusy()) return;
    if (!force && projectTree() !== null) return;
    projectTreeBusy.set(true);
    projectTreeError.set("");
    try {
      const res = await api("/project/tree", { workspace: p.root });
      if (project()?.id !== p.id) return; // project changed while loading
      projectTree.set(res.files || []);
      projectTreeTruncated.set(!!res.truncated);
    } catch (err) {
      projectTreeError.set("读取项目目录失败: " + String(err));
    } finally {
      projectTreeBusy.set(false);
    }
  };

  /** Resets the cached tree when the project changes. */
  const resetProjectTree = () => {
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

  /** Opens the in-app review overlay for a workspace-relative file and loads its text. */
  const openFileReview = async (relPath: string): Promise<void> => {
    const p = project();
    if (!p || !relPath) return;
    reviewPath.set(relPath);
    reviewContent.set(null);
    reviewBinary.set(false);
    reviewTruncated.set(false);
    reviewError.set("");
    reviewLoading.set(true);
    try {
      const res = await api("/file/content", { workspace: p.root, path: relPath });
      if (reviewPath() !== relPath) return; // another file was opened meanwhile
      reviewBinary.set(!!res.binary);
      reviewTruncated.set(!!res.truncated);
      reviewContent.set(typeof res.content === "string" ? res.content : "");
    } catch (err) {
      if (reviewPath() !== relPath) return;
      reviewError.set("读取文件失败: " + String(err));
    } finally {
      if (reviewPath() === relPath) reviewLoading.set(false);
    }
  };

  const closeFileReview = () => {
    reviewPath.set(null);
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
    if (err) setNotice("打开文件失败: " + err);
  };

  return {
    loadProjectTree, resetProjectTree, selectInspectorTab,
    openFileReview, closeFileReview, openReviewInEditor,
  };
}

export type FilesState = ReturnType<typeof createFiles>;
