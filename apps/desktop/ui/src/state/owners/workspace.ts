import { signal } from "nsh";
import type { NavPage } from "../../lib/navigation";
import type { SettingsSectionId } from "../../lib/settings";
import { createStateCommands, toPublicState } from "../publicState";

/** Navigation, settings visibility and file/right-panel presentation. */
export function createWorkspaceState() {
  const settingsOpen = signal(false);
  const settingsSection = signal<SettingsSectionId>("general");
  const onboardingOpen = signal(false);
  // Reselecting the current page refreshes its data without remounting it.
  const nav = signal<NavPage>("chat", { equals: false });
  const rightPanelClosed = signal<Record<string, boolean>>({ chat: true });
  const inspectorTab = signal<"overview" | "tree" | "approval">("overview");
  const inspectorTabChosen = signal(false);
  const projectTree = signal<string[] | null>(null);
  const projectTreeBusy = signal(false);
  const projectTreeError = signal("");
  const projectTreeTruncated = signal(false);
  const treeExpanded = signal<Record<string, boolean>>({});
  const reviewTarget = signal<{ line: number; endLine?: number } | null>(null);
  const reviewPath = signal<string | null>(null);
  const reviewContent = signal<string | null>(null);
  const reviewBinary = signal(false);
  const reviewTruncated = signal(false);
  const reviewError = signal("");
  const reviewLoading = signal(false);
  const notice = signal("");
  const state = {
    settingsOpen, settingsSection, onboardingOpen, nav, rightPanelClosed, inspectorTab,
    inspectorTabChosen, projectTree, projectTreeBusy, projectTreeError, projectTreeTruncated,
    treeExpanded, reviewTarget, reviewPath, reviewContent, reviewBinary, reviewTruncated,
    reviewError, reviewLoading, notice,
  };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type WorkspaceState = ReturnType<typeof createWorkspaceState>;
