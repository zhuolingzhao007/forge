import { msgKey } from "../i18n";
import { allowedNavIds } from "./scope";
export const NAV_GROUPS = [
  {
    label: msgKey("common.work"),
    items: [
      { id: "chat", label: msgKey("nav.chat"), icon: "message-square" },
      { id: "team", label: msgKey("orgTeam.navLabel"), icon: "bot" },
    ],
  },
  {
    label: msgKey("common.engineering"),
    items: [
      { id: "git", label: msgKey("nav.git"), icon: "git-branch" },
      { id: "graph", label: msgKey("graph.mapTitle"), icon: "map" },
    ],
  },
] as const;

export type NavItem = (typeof NAV_GROUPS)[number]["items"][number];

// Task history opens from “最近任务 → 全部”.
export type NavPage = NavItem["id"] | "runs";

/** Navigation groups visible in the given product scope stage. */
export function visibleNavGroups(scope: unknown) {
  const allowed = allowedNavIds(scope);
  return NAV_GROUPS.map((group) => ({
    ...group,
    items: group.items.filter((item) => allowed.includes(item.id)),
  })).filter((group) => group.items.length > 0);
}
