import { t } from "../i18n";

/** A file or folder in the project tree built from workspace-relative paths. */
export type FileTreeNode = {
  /** Display name (last path segment). */
  name: string;
  /** Workspace-relative path; "" for the root. */
  path: string;
  /** Whether this node is a directory. */
  dir: boolean;
  children: FileTreeNode[];
};

/**
 * Builds a sorted folder tree from a flat list of workspace-relative paths.
 * Files win over folders when a path and a directory share a name (rare, but
 * the file is kept alongside the directory's children).
 */
export function buildFileTree(paths: string[], rootName: string): FileTreeNode {
  const root: FileTreeNode = { name: rootName || t("common.project"), path: "", dir: true, children: [] };
  const dirs = new Map<string, FileTreeNode>();
  dirs.set("", root);
  const ensureDir = (path: string): FileTreeNode => {
    const existing = dirs.get(path);
    if (existing) return existing;
    const slash = path.lastIndexOf("/");
    const parentPath = slash >= 0 ? path.slice(0, slash) : "";
    const parent = ensureDir(parentPath);
    const node: FileTreeNode = { name: path.slice(slash + 1), path, dir: true, children: [] };
    parent.children.push(node);
    dirs.set(path, node);
    return node;
  };
  for (const raw of paths) {
    const path = raw.replace(/^\.?\//, "");
    if (!path) continue;
    const slash = path.lastIndexOf("/");
    const parent = ensureDir(slash >= 0 ? path.slice(0, slash) : "");
    parent.children.push({ name: path.slice(slash + 1), path, dir: false, children: [] });
  }
  const sortNode = (node: FileTreeNode) => {
    node.children.sort((a, b) => {
      if (a.dir !== b.dir) return a.dir ? -1 : 1;
      return a.name.localeCompare(b.name);
    });
    for (const child of node.children) {
      if (child.dir) sortNode(child);
    }
  };
  sortNode(root);
  return root;
}

/** Flattens a tree into visible rows, honoring the expanded-folder set (undefined = collapsed). */
export function visibleTreeRows(
  root: FileTreeNode,
  expanded: Record<string, boolean>,
): { node: FileTreeNode; depth: number }[] {
  const out: { node: FileTreeNode; depth: number }[] = [];
  const walk = (node: FileTreeNode, depth: number) => {
    out.push({ node, depth });
    if (node.dir && expanded[node.path || ""] === true) {
      for (const child of node.children) walk(child, depth + 1);
    }
  };
  walk(root, 0);
  return out;
}

/** A visible tree row with connector-line metadata for tree guide rendering. */
export type FileTreeGuideRow = {
  node: FileTreeNode;
  depth: number;
  /** Whether this node is the last sibling under its parent (draws `└─` instead of `├─`). */
  isLast: boolean;
  /** `isLast` for ancestors at depth 1..depth-1 (index k = ancestor at depth k+1). */
  ancestorLast: boolean[];
  /** Paths for ancestors at depth 1..depth-1 (index k = ancestor at depth k+1). */
  ancestorPaths: string[];
};

/**
 * Flattens a tree into visible rows with sibling/ancestor metadata needed to draw
 * crisp `├─` / `└─` branch connectors and active-path highlights.
 */
export function visibleTreeRowsWithGuides(
  root: FileTreeNode,
  expanded: Record<string, boolean>,
): FileTreeGuideRow[] {
  const out: FileTreeGuideRow[] = [];
  const walk = (
    node: FileTreeNode,
    depth: number,
    isLast: boolean,
    ancestorLast: boolean[],
    ancestorPaths: string[],
  ) => {
    out.push({ node, depth, isLast, ancestorLast, ancestorPaths });
    if (node.dir && expanded[node.path || ""] === true) {
      const kids = node.children;
      kids.forEach((child, i) => {
        const childIsLast = i === kids.length - 1;
        walk(
          child,
          depth + 1,
          childIsLast,
          depth === 0 ? [] : [...ancestorLast, isLast],
          depth === 0 ? [] : [...ancestorPaths, node.path],
        );
      });
    }
  };
  walk(root, 0, true, [], []);
  return out;
}

/** Default expansion: every folder expanded up to `maxDepth` levels (root = 0), the rest collapsed. */
export function defaultExpanded(root: FileTreeNode, maxDepth = 2): Record<string, boolean> {
  const out: Record<string, boolean> = {};
  const walk = (node: FileTreeNode, depth: number) => {
    if (!node.dir) return;
    out[node.path] = depth < maxDepth;
    for (const child of node.children) walk(child, depth + 1);
  };
  walk(root, 0);
  return out;
}
