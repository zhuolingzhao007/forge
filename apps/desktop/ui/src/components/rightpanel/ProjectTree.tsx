import { computed, Text, View } from "nsh";
import { Icon } from "ui-native";
import { isNewFileDiff } from "../../lib/diff";
import { buildFileTree, defaultExpanded, visibleTreeRows } from "../../lib/fileTree";
import { mergeChanges, uiToolsFromCalls } from "../../lib/turns";
import type { AppState } from "../../store";
import type { FileRow } from "./presenter";

/** Tree row for the project tree: folders toggle, files open the review overlay. */
function TreeRow(props: {
  node: () => { name: string; path: string; dir: boolean; children: unknown[] };
  depth: () => number;
  expanded: () => boolean;
  isChanged: () => string | null;
  selected: () => boolean;
  onToggle: () => void;
  onOpen: () => void;
}) {
  const pad = () => 6 + props.depth() * 12;
  return (
    <View
      class={
        "flex-row items-center gap-[5px] rounded-[6px] py-[3px] transition duration-150 " +
        (props.selected() ? "bg-accent-weak" : "hover:bg-surface-2")
      }
      style={{ paddingLeft: pad(), paddingRight: 6 }}
      role="button"
      accessibilityLabel={(props.node().dir ? "文件夹 " : "文件 ") + props.node().path}
      onPress={() => (props.node().dir ? props.onToggle() : props.onOpen())}
    >
      <Text class="text-faint" style={{ width: 12, fontSize: 9, textAlign: "center" }}>
        {props.node().dir ? (props.expanded() ? "▾" : "▸") : ""}
      </Text>
      <View class="text-faint">
        <Icon name={props.node().dir ? "folder" : "file"} size={13} />
      </View>
      <Text
        class="font-mono text-[11.5px] text-foreground flex-1 truncate"
        style={{ fontWeight: props.node().dir ? 550 : 400 }}
      >
        {props.node().name}
      </Text>
      <If when={props.isChanged() !== null}>
        <View class={props.isChanged() === "A" ? "rounded-[4px] bg-success-weak px-[4px] py-[1px]" : "rounded-[4px] bg-accent-weak px-[4px] py-[1px]"}>
          <Text
            class={props.isChanged() === "A" ? "text-success" : "text-accent"}
            style={{ fontSize: 9.5, fontWeight: 650 }}
          >
            {props.isChanged() || ""}
          </Text>
        </View>
      </If>
    </View>
  );
}

/** Project file tree for the right panel; changed files carry A/M badges. */
export function ProjectTree(props: { s: AppState; files: () => FileRow[] }) {
  const s = props.s;
  const tree = computed(() => {
    const files = s.projectTree();
    if (files === null) return null;
    return buildFileTree(files, s.project()?.name || "项目");
  });
  /** Effective expanded map: the user's toggles once any exist, else the default (top two levels). */
  const expandedMap = computed<Record<string, boolean>>(() => {
    const root = tree();
    if (!root) return {};
    const saved = s.treeExpanded();
    return Object.keys(saved).length === 0 ? defaultExpanded(root, 2) : saved;
  });
  const treeRows = computed(() => {
    const root = tree();
    if (!root) return [];
    return visibleTreeRows(root, expandedMap());
  });
  const toggleFolder = (path: string) => {
    const base = expandedMap();
    s.treeExpanded.update((map) => ({ ...base, ...map, [path]: !(base[path] === true) }));
  };
  /** Badge (A/M) for a tree file, from the changed-file list or the run's merged diffs. */
  const changeBadge = (path: string): string | null => {
    const row = props.files().find((f) => f.path === path);
    if (row) return row.tool === "write_file" ? "A" : "M";
    const merged = mergeChanges(uiToolsFromCalls(s.toolCalls()), s.files());
    const hit = merged.find((c) => c.path === path);
    if (!hit) return null;
    return isNewFileDiff(hit.diff) || hit.tool === "write_file" ? "A" : "M";
  };
  return (
    <View class="flex-col px-2 py-2">
      <If when={s.projectTreeBusy() && s.projectTree() === null}>
        <View class="items-center py-6">
          <Text class="text-[12px] text-muted-foreground">正在读取项目目录…</Text>
        </View>
      </If>
      <If when={s.projectTreeError() !== ""}>
        <View class="flex-col items-center gap-2 py-6 px-2">
          <Text class="text-[12px] text-danger text-center">{s.projectTreeError()}</Text>
          <View
            class="rounded-[8px] border border-border bg-surface px-3 py-[5px]"
            role="button"
            accessibilityLabel="重试"
            onPress={() => void s.loadProjectTree(true)}
          >
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>重试</Text>
          </View>
        </View>
      </If>
      <If when={s.projectTreeError() === "" && s.projectTree() !== null && s.projectTree()!.length === 0}>
        <View class="items-center py-6">
          <Text class="text-[12px] text-muted-foreground">项目中没有可显示的文本文件。</Text>
        </View>
      </If>
      <Each of={treeRows()} key={(row) => row.node.path || "root"}>
        {(row) => (
          <TreeRow
            node={() => row().node}
            depth={() => row().depth}
            expanded={() => expandedMap()[row().node.path] === true}
            isChanged={() => (row().node.dir ? null : changeBadge(row().node.path))}
            selected={() => !row().node.dir && s.reviewPath() === row().node.path}
            onToggle={() => toggleFolder(row().node.path)}
            onOpen={() => void s.openFileReview(row().node.path)}
          />
        )}
      </Each>
      <If when={s.projectTreeTruncated()}>
        <Text class="text-[11px] text-faint px-1.5 pt-2">文件较多，仅显示前 5000 个。</Text>
      </If>
    </View>
  );
}
