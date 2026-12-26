export const NAV_GROUPS = [
  {
    label: "工作",
    items: [
      { id: "chat", label: "对话", icon: "message-square" },
      { id: "team", label: "团队", icon: "user" },
    ],
  },
  {
    label: "工程",
    items: [
      { id: "git", label: "Git", icon: "git-branch" },
      { id: "verify", label: "验证", icon: "circle-check" },
      { id: "graph", label: "代码图", icon: "search" },
    ],
  },
] as const;

export type NavItem = (typeof NAV_GROUPS)[number]["items"][number];

// Task history opens from “最近任务 → 全部”.
export type NavPage = NavItem["id"] | "runs";
