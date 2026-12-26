import { computed, signal, Text, View } from "nsh";
import {
  Button,
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
  Separator,
} from "nsh-shadcn";
import { Icon } from "ui-native";
import { isNewFileDiff } from "../../lib/diff";
import { buildFileTree, defaultExpanded, visibleTreeRowsWithGuides, type FileTreeNode } from "../../lib/fileTree";
import { mergeChanges, uiToolsFromCalls } from "../../lib/turns";
import type { AppState } from "../../store";
import type { FileRow } from "./presenter";

const ROW_HEIGHT = 26;
const GUIDE_WIDTH = 14;
const CHEVRON_WIDTH = 14;
const GUIDE_LINE_COLOR = "#d4d4d8";
const GUIDE_ACTIVE_COLOR = "#818cf8";

/** Per-file-type icon and tint (code / config / docs / scripts / images / default). */
function fileVisual(name: string): { icon: string; cls: string } {
  const lower = name.toLowerCase();
  const dot = lower.lastIndexOf(".");
  const ext = dot >= 0 ? lower.slice(dot + 1) : "";
  if (["ts", "tsx", "js", "jsx", "mjs", "cjs", "rs", "go", "py", "swift", "java", "kt", "c", "h", "cpp", "hpp", "cs", "rb", "php"].includes(ext)) {
    return { icon: "file-code", cls: "text-accent" };
  }
  if (["json", "toml", "yaml", "yml", "lock", "env", "ini", "conf", "xml", "plist"].includes(ext)) {
    return { icon: "file-json", cls: "text-warning" };
  }
  if (["md", "mdx", "txt", "rst", "pdf", "doc", "docx"].includes(ext)) {
    return { icon: "file-text", cls: "text-muted-foreground" };
  }
  if (["sh", "bash", "zsh", "fish", "bat", "cmd", "ps1"].includes(ext)) {
    return { icon: "file-terminal", cls: "text-success" };
  }
  if (["png", "jpg", "jpeg", "gif", "svg", "webp", "ico", "bmp"].includes(ext)) {
    return { icon: "file-image", cls: "text-muted-foreground" };
  }
  return { icon: "file", cls: "text-faint" };
}

/** Continuation column indices (0..visualDepth-2) for ancestors that still have following siblings. */
function contColumns(visualDepth: number): number[] {
  const out: number[] = [];
  for (let c = 0; c < visualDepth - 1; c++) out.push(c);
  return out;
}

function basename(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash >= 0 ? path.slice(slash + 1) : path;
}

function dirname(path: string): string {
  const slash = path.lastIndexOf("/");
  return slash >= 0 ? path.slice(0, slash) : "";
}

/** Refined change badge: emerald A (added) / amber M (modified). */
function ChangeBadge(props: { kind: string }) {
  const added = () => props.kind === "A";
  return (
    <View
      class={"items-center justify-center rounded-[4px] px-[5px] " + (added() ? "bg-success-weak" : "bg-warning-weak")}
      style={{ height: 15, flexShrink: 0 }}
    >
      <Text
        class={added() ? "text-success" : "text-warning"}
        style={{ fontSize: 9.5, fontWeight: 700, lineHeight: 15 }}
      >
        {props.kind}
      </Text>
    </View>
  );
}

/** Tree row for the project tree: folders toggle, files open the review overlay. */
function TreeRow(props: {
  node: () => FileTreeNode;
  depth: () => number;
  expanded: () => boolean;
  isLast: () => boolean;
  ancestorLast: () => boolean[];
  ancestorPaths: () => string[];
  activePath: () => string | null;
  isChanged: () => string | null;
  selected: () => boolean;
  onToggle: () => void;
  onOpen: () => void;
}) {
  const dir = () => props.node().dir;
  const v = () => props.depth();
  const pathActive = () => {
    if (props.selected()) return true;
    const active = props.activePath();
    return !!active && active.startsWith(props.node().path + "/");
  };
  const contActive = (col: number) => {
    const active = props.activePath();
    const ancPath = props.ancestorPaths()[col + 1];
    return !!active && !!ancPath && active.startsWith(ancPath + "/");
  };
  const contVisible = (col: number) => props.ancestorLast()[col + 1] === false;
  return (
    <View
      class={
        "flex-row items-center rounded-[6px] transition duration-150 " +
        (props.selected() ? "bg-accent-weak" : "hover:bg-surface-2")
      }
      style={{ height: ROW_HEIGHT, paddingRight: 6, minWidth: 0 }}
      role="button"
      accessibilityLabel={(dir() ? "文件夹 " : "文件 ") + props.node().path}
      onPress={() => (dir() ? props.onToggle() : props.onOpen())}
    >
      <Each of={contColumns(v())} key={(c) => "c" + c}>
        {(col) => (
          <View style={{ width: GUIDE_WIDTH, height: ROW_HEIGHT, position: "relative", flexShrink: 0 }}>
            <If when={contVisible(col())}>
              <View
                class="absolute"
                style={{
                  left: 6,
                  top: 0,
                  width: 1,
                  height: ROW_HEIGHT,
                  backgroundColor: contActive(col()) ? GUIDE_ACTIVE_COLOR : GUIDE_LINE_COLOR,
                }}
              />
            </If>
          </View>
        )}
      </Each>
      <If when={v() >= 1}>
        <View style={{ width: GUIDE_WIDTH, height: ROW_HEIGHT, position: "relative", flexShrink: 0 }}>
          <View
            class="absolute"
            style={{
              left: 6,
              top: 0,
              width: 1,
              height: 12,
              backgroundColor: pathActive() ? GUIDE_ACTIVE_COLOR : GUIDE_LINE_COLOR,
            }}
          />
          <View
            class="absolute"
            style={{
              left: 6,
              top: 12,
              width: GUIDE_WIDTH - 6,
              height: 1,
              backgroundColor: pathActive() ? GUIDE_ACTIVE_COLOR : GUIDE_LINE_COLOR,
            }}
          />
          <If when={!props.isLast()}>
            <View
              class="absolute"
              style={{
                left: 6,
                top: 13,
                width: 1,
                height: 13,
                backgroundColor: pathActive() ? GUIDE_ACTIVE_COLOR : GUIDE_LINE_COLOR,
              }}
            />
          </If>
        </View>
      </If>
      <View class="items-center justify-center" style={{ width: CHEVRON_WIDTH, height: ROW_HEIGHT, flexShrink: 0, position: "relative" }}>
        <If when={dir()}>
          <View class="text-faint">
            <Icon name={props.expanded() ? "chevron-down" : "chevron-right"} size={11} />
          </View>
        </If>
        <If when={dir() && props.expanded() && props.node().children.length > 0}>
          <View
            class="absolute"
            style={{
              left: 6,
              top: 13,
              width: 1,
              height: 13,
              backgroundColor: pathActive() ? GUIDE_ACTIVE_COLOR : GUIDE_LINE_COLOR,
            }}
          />
        </If>
      </View>
      <View
        class={"mr-1 " + (dir() ? (props.expanded() ? "text-foreground" : "text-muted-foreground") : fileVisual(props.node().name).cls)}
        style={{ flexShrink: 0 }}
      >
        <Icon name={dir() ? (props.expanded() ? "folder-open" : "folder") : fileVisual(props.node().name).icon} size={13} />
      </View>
      <Text
        class={
          "flex-1 truncate text-[12px] " +
          (props.selected() ? "text-accent" : dir() ? "text-foreground font-medium" : "text-foreground")
        }
      >
        {props.node().name}
      </Text>
      <If when={props.isChanged() !== null}>
        <View style={{ marginLeft: 6 }}>
          <ChangeBadge kind={props.isChanged() || ""} />
        </View>
      </If>
    </View>
  );
}

/** Project file tree for the right panel; changed files carry A/M badges. */
export function ProjectTree(props: { s: AppState; files: () => FileRow[] }) {
  const s = props.s;
  const filter = signal("");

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
    // The project root is rendered as the panel header; skip its synthetic row.
    return visibleTreeRowsWithGuides(root, expandedMap()).filter((r) => r.node.path !== "");
  });
  const filteredFiles = computed(() => {
    const q = filter().trim().toLowerCase();
    if (!q) return [];
    const all = s.projectTree();
    if (!all) return [];
    return all.filter((p) => p.toLowerCase().includes(q)).slice(0, 200);
  });
  const isFiltering = () => filter().trim() !== "";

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

  const projectName = () => s.project()?.name || "项目";
  const fileCount = () => s.projectTree()?.length ?? 0;

  return (
    <View class="flex-col" style={{ minHeight: 0 }}>
      {/* Project header */}
      <View class="flex-row items-center gap-2.5 px-3 pt-3 pb-2.5">
        <View
          class="items-center justify-center rounded-[8px] border border-border bg-surface-2"
          style={{ width: 28, height: 28, flexShrink: 0 }}
        >
          <View class="text-muted-foreground">
            <Icon name="folder-open" size={14} />
          </View>
        </View>
        <View class="flex-col flex-1" style={{ minWidth: 0 }}>
          <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
            {projectName()}
          </Text>
          <Text class="text-[11px] text-muted-foreground">
            {fileCount()} 个文件
          </Text>
        </View>
        <Button
          variant="ghost"
          size="icon-xs"
          accessibilityLabel="刷新项目目录"
          testID="project-tree-refresh"
          onPress={() => void s.loadProjectTree(true)}
          class="rounded-[6px] text-muted-foreground hover:text-foreground"
        >
          <View class={s.projectTreeBusy() ? "animate-spin" : ""}>
            <Icon name="refresh-cw" size={12} />
          </View>
        </Button>
      </View>

      {/* File filter */}
      <View class="px-3 pb-2">
        <InputGroup class="h-[28px] rounded-[7px] border border-border bg-surface-2">
          <InputGroupAddon align="inline-start" icon="search" />
          <InputGroupInput
            value={filter()}
            onChange={(e) => filter.set(e.value)}
            placeholder="筛选文件…"
            testID="project-tree-filter"
            class="text-[12px] text-foreground placeholder:text-faint"
          />
        </InputGroup>
      </View>

      <Separator class="mx-3" />

      {/* Body */}
      <View class="flex-col px-2 py-2" style={{ minHeight: 0 }}>
        <If when={s.projectTreeBusy() && s.projectTree() === null}>
          <View class="flex-col gap-1.5 px-2 py-3">
            <Each of={[0, 1, 2, 3]} key={(i) => "sk" + i}>
              {(i) => (
                <View class="flex-row items-center gap-2" style={{ height: 20, paddingLeft: i() * 14 }}>
                  <View class="rounded-[4px] bg-surface-2" style={{ width: 14, height: 14 }} />
                  <View class="rounded-[4px] bg-surface-2" style={{ width: 120 - i() * 18, height: 10 }} />
                </View>
              )}
            </Each>
          </View>
        </If>

        <If when={s.projectTreeError() !== ""}>
          <View class="flex-col items-center gap-2.5 py-6 px-2">
            <View class="text-danger">
              <Icon name="circle-alert" size={18} />
            </View>
            <Text class="text-[12px] text-danger text-center">{s.projectTreeError()}</Text>
            <Button
              variant="outline"
              size="sm"
              accessibilityLabel="重试"
              onPress={() => void s.loadProjectTree(true)}
              class="rounded-[7px]"
            >
              <Text class="text-[12px] text-foreground">重试</Text>
            </Button>
          </View>
        </If>

        <If when={s.projectTreeError() === "" && s.projectTree() !== null && s.projectTree()!.length === 0}>
          <View class="flex-col items-center gap-2 py-8">
            <View class="text-faint">
              <Icon name="folder" size={20} />
            </View>
            <Text class="text-[12px] text-muted-foreground">项目中没有可显示的文本文件。</Text>
          </View>
        </If>

        <If when={s.projectTreeError() === "" && s.projectTree() !== null && isFiltering()}>
          <If when={filteredFiles().length === 0}>
            <View class="flex-col items-center gap-1.5 py-8">
              <View class="text-faint">
                <Icon name="search" size={18} />
              </View>
              <Text class="text-[12px] text-muted-foreground">没有匹配「{filter().trim()}」的文件</Text>
            </View>
          </If>
          <Each of={filteredFiles()} key={(p) => "hit:" + p}>
            {(p) => (
              <View
                class="flex-row items-center rounded-[6px] transition duration-150 hover:bg-surface-2"
                style={{ height: ROW_HEIGHT, paddingRight: 6, minWidth: 0 }}
                role="button"
                accessibilityLabel={"文件 " + p()}
                onPress={() => void s.openFileReview(p())}
              >
                <View class={"mr-1 " + fileVisual(basename(p())).cls} style={{ flexShrink: 0 }}>
                  <Icon name={fileVisual(basename(p())).icon} size={13} />
                </View>
                <View class="flex-col flex-1" style={{ minWidth: 0 }}>
                  <Text class="text-[12px] text-foreground truncate" style={{ lineHeight: 14 }}>
                    {basename(p())}
                  </Text>
                  <Text class="text-[10px] text-faint truncate" style={{ lineHeight: 12 }}>
                    {dirname(p()) || "."}
                  </Text>
                </View>
                <If when={changeBadge(p()) !== null}>
                  <View style={{ marginLeft: 6 }}>
                    <ChangeBadge kind={changeBadge(p()) || ""} />
                  </View>
                </If>
              </View>
            )}
          </Each>
        </If>

        <If when={s.projectTreeError() === "" && s.projectTree() !== null && !isFiltering()}>
          <Each of={treeRows()} key={(row) => row.node.path || "root"}>
            {(row) => (
              <TreeRow
                node={() => row().node}
                depth={() => row().depth - 1}
                expanded={() => expandedMap()[row().node.path] === true}
                isLast={() => row().isLast}
                ancestorLast={() => row().ancestorLast}
                ancestorPaths={() => row().ancestorPaths}
                activePath={() => s.reviewPath()}
                isChanged={() => (row().node.dir ? null : changeBadge(row().node.path))}
                selected={() => !row().node.dir && s.reviewPath() === row().node.path}
                onToggle={() => toggleFolder(row().node.path)}
                onOpen={() => void s.openFileReview(row().node.path)}
              />
            )}
          </Each>
        </If>

        <If when={s.projectTreeTruncated()}>
          <Text class="text-[11px] text-faint px-2 pt-2">文件较多，仅显示前 5000 个。</Text>
        </If>
      </View>
    </View>
  );
}
