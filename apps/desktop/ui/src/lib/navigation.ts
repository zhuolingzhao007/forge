import { msgKey } from "../i18n";
export const NAV_GROUPS = [
  {
    label: msgKey("common.work"),
    items: [
      { id: "chat", label: msgKey("nav.chat"), icon: "message-square" },
      { id: "team", label: msgKey("common.team"), icon: "user" },
    ],
  },
  {
    label: msgKey("common.engineering"),
    items: [
      { id: "git", label: msgKey("nav.git"), icon: "git-branch" },
      { id: "verify", label: msgKey("verify.title"), icon: "circle-check" },
      { id: "graph", label: msgKey("graph.mapTitle"), icon: "layers" },
    ],
  },
] as const;

export type NavItem = (typeof NAV_GROUPS)[number]["items"][number];

// Task history opens from “最近任务 → 全部”.
export type NavPage = NavItem["id"] | "runs";
