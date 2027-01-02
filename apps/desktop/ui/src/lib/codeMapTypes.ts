import type { CodeMapEdge } from "../api/generated";

export type CodeMapDirection = "rows" | "columns";

export type CodeMapBox = { x: number; y: number; w: number; h: number };
export type CodeMapRoute = {
  edgeKey: string;
  from: string;
  to: string;
  kind: CodeMapEdge["kind"];
  points: { x: number; y: number }[];
  label?: { text: string; box: CodeMapBox; anchor: { x: number; y: number } };
};
