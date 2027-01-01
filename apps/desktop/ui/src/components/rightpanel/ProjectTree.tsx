import { computed, effect, reduceMotion, signal, Text, token, View } from "nsh";
import type { ViewRef } from "nsh";
import { SwitchView } from "../../ui/MotionView";
import { COLOR_MOTION_CLASS, GLYPH_IN, MOTION } from "../../ui/motion";
import {
  Button,
  InputGroup,
  InputGroupAddon,
  InputGroupInput,
  Separator,
} from "../../ui/shadcn";
import { Icon, SvgIcon } from "ui-native";
import { isNewFileDiff } from "../../lib/diff";
import { iconMarkup, resolveFileIcon, resolveFolderIcon, type FileIconPack } from "../../lib/fileIcons";
import { buildFileTree, defaultExpanded, visibleTreeRowsWithGuides, type FileTreeNode } from "../../lib/fileTree";
import { mergeChanges, uiToolsFromCalls } from "../../lib/turns";
import { fetchFileIconPack } from "../../state/fileIcons";
import type { AppState } from "../../store";
import type { FileRow } from "./presenter";
import { t } from "../../i18n";

const ROW_HEIGHT = 26;
const INDENT = 26;
const ICON_PAD = 10;
// 1px spine centered under the 13px icon (icon spans ICON_PAD..ICON_PAD+13).
const SPINE_X = ICON_PAD + 6;
const ARM_GAP = 6;
const ELBOW_RADIUS = 6;

/** Icon from the resource pack when loaded, else the built-in Lucide fallback. */
function TreeIcon(props: {
  pack: () => FileIconPack | null;
  icon: () => string | null;
  fallback: () => string;
  size: number;
}) {
  const markup = () => iconMarkup(props.pack(), props.icon());
  return (
    <If when={markup() !== ""} else={<Icon name={props.fallback()} size={props.size} />}>
      <SvgIcon markup={markup()} size={props.size} />
    </If>
  );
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
  pack: () => FileIconPack | null;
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
  const lineColor = () => (pathActive() ? token("accent") : token("border"));
  const contActive = (col: number) => {
    const active = props.activePath();
    const ancPath = props.ancestorPaths()[col];
    return !!active && !!ancPath && active.startsWith(ancPath + "/");
  };
  const contVisible = (col: number) => props.ancestorLast()[col] === false;
  const contColumns = () => {
    const out: number[] = [];
    for (let c = 0; c < v() - 1; c++) out.push(c);
    return out;
  };
  // Branch spine sits under the parent folder icon center.
  const branchX = () => (v() - 1) * INDENT + SPINE_X;
  // Horizontal arm runs from the branch spine to ARM_GAP before the icon.
  const armWidth = INDENT + ICON_PAD - ARM_GAP - SPINE_X;
  const iconId = () =>
    dir()
      ? resolveFolderIcon(props.pack(), props.node().name, props.expanded())
      : resolveFileIcon(props.pack(), props.node().name);
  const fallbackIcon = () => (dir() ? (props.expanded() ? "folder-open" : "folder") : "file");
  return (
    <View
      class={
        "flex-row items-center rounded-[6px] " + COLOR_MOTION_CLASS + " " +
        (props.selected() ? "bg-accent-weak" : "hover:bg-surface-2")
      }
      style={{ height: ROW_HEIGHT, paddingRight: 6, minWidth: 0, position: "relative" }}
      role="button"
      accessibilityState={{ expanded: dir() ? props.expanded() : undefined }}
      accessibilityLabel={(dir() ? t("common.folder") : t("git.filePrefix")) + props.node().path}
      onPress={() => (dir() ? props.onToggle() : props.onOpen())}
    >
      {/* Connector lines only (no chevrons): continuation spines, curved branch elbows, parent stubs. */}
      <View
        class="absolute"
        style={{ left: 0, top: 0, width: "100%", height: ROW_HEIGHT, pointerEvents: "none" }}
      >
        <Each of={contColumns()} key={(c) => "c" + c}>
          {(col) => (
            <If when={contVisible(col())}>
              <View
                class="absolute"
                style={{
                  left: col() * INDENT + SPINE_X,
                  top: 0,
                  width: 1,
                  height: ROW_HEIGHT,
                  backgroundColor: contActive(col()) ? token("accent") : token("border"),
                }}
              />
            </If>
          )}
        </Each>
        <If when={v() >= 1}>
          <>
            <If when={!props.isLast()}>
              <View
                class="absolute"
                style={{ left: branchX(), top: 0, width: 1, height: ROW_HEIGHT, backgroundColor: lineColor() }}
              />
            </If>
            <View
              class="absolute"
              style={{
                left: branchX(),
                top: 0,
                width: armWidth,
                height: 13.5,
                borderLeftWidth: 1,
                borderBottomWidth: 1,
                borderBottomLeftRadius: ELBOW_RADIUS,
                borderColor: lineColor(),
              }}
            />
          </>
        </If>
        <If when={dir() && props.expanded() && props.node().children.length > 0}>
          <View
            class="absolute"
            style={{
              left: v() * INDENT + SPINE_X,
              // Starts at the bottom edge of the 13px icon (centered in the row), not behind it.
              top: 18,
              width: 1,
              height: ROW_HEIGHT - 18,
              backgroundColor: lineColor(),
            }}
          />
        </If>
      </View>
      <View style={{ width: v() * INDENT + ICON_PAD, height: ROW_HEIGHT, flexShrink: 0 }} />
      <SwitchView identity={dir() ? props.expanded() : props.selected()} preset={GLYPH_IN} class="mr-1" style={{ flexShrink: 0 }} testID={"tree-icon-" + props.node().path}>
        <TreeIcon pack={props.pack} icon={iconId} fallback={fallbackIcon} size={13} />
      </SwitchView>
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
  const iconPack = signal<FileIconPack | null>(null);
  const treeLayout = signal<ViewRef>();

  effect(() => {
    if (iconPack()) return;
    const timer = setTimeout(() => {
      void fetchFileIconPack().then((pack) => {
        if (pack) iconPack.set(pack);
      });
    }, 0);
    return () => clearTimeout(timer);
  });

  const tree = computed(() => {
    const files = s.projectTree();
    if (files === null) return null;
    return buildFileTree(files, s.project()?.name || t("common.project"));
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
    if (!reduceMotion()) treeLayout()?.animateLayout({ type: "easeInEaseOut", duration: MOTION.slow });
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

  const projectName = () => s.project()?.name || t("common.project");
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
            {t("common.fileCountLabel", { count: fileCount() })}
          </Text>
        </View>
        <Button
          variant="ghost"
          size="icon-xs"
          accessibilityLabel={t("action.refreshProjectFiles")}
          testID="project-tree-refresh"
          onPress={() => void s.loadProjectTree(true)}
          class="rounded-[6px] text-muted-foreground hover:text-foreground"
        >
          <View class={s.projectTreeBusy() ? "animate-spin motion-reduce:animate-none" : ""}>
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
            placeholder={t("common.filterFilesPlaceholder")}
            testID="project-tree-filter"
            class="text-[12px] text-foreground placeholder:text-faint"
          />
        </InputGroup>
      </View>

      <Separator class="mx-3" />

      {/* Body */}
      <View ref={treeLayout} class="flex-col px-2 py-2" style={{ minHeight: 0 }}>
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
              accessibilityLabel={t("action.retry")}
              onPress={() => void s.loadProjectTree(true)}
              class="rounded-[7px]"
            >
              <Text class="text-[12px] text-foreground">{t("action.retry")}</Text>
            </Button>
          </View>
        </If>

        <If when={s.projectTreeError() === "" && s.projectTree() !== null && s.projectTree()!.length === 0}>
          <View class="flex-col items-center gap-2 py-8">
            <View class="text-faint">
              <Icon name="folder" size={20} />
            </View>
            <Text class="text-[12px] text-muted-foreground">{t("project.noTextFiles")}</Text>
          </View>
        </If>

        <If when={s.projectTreeError() === "" && s.projectTree() !== null && isFiltering()}>
          <If when={filteredFiles().length === 0}>
            <View class="flex-col items-center gap-1.5 py-8">
              <View class="text-faint">
                <Icon name="search" size={18} />
              </View>
              <Text class="text-[12px] text-muted-foreground">{t("common.noMatchingFiles", { query: filter().trim() })}</Text>
            </View>
          </If>
          <Each of={filteredFiles()} key={(p) => "hit:" + p}>
            {(p) => (
              <View
                class={"flex-row items-center rounded-[6px] hover:bg-surface-2 " + COLOR_MOTION_CLASS}
                style={{ height: ROW_HEIGHT, paddingRight: 6, minWidth: 0 }}
                role="button"
                accessibilityLabel={t("git.filePrefix") + p()}
                onPress={() => void s.openFileReview(p())}
              >
                <View class="mr-1" style={{ flexShrink: 0 }}>
                  <TreeIcon
                    pack={() => iconPack()}
                    icon={() => resolveFileIcon(iconPack(), basename(p()))}
                    fallback={() => "file"}
                    size={13}
                  />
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
                pack={() => iconPack()}
                onToggle={() => toggleFolder(row().node.path)}
                onOpen={() => void s.openFileReview(row().node.path)}
              />
            )}
          </Each>
        </If>

        <If when={s.projectTreeTruncated()}>
          <Text class="text-[11px] text-faint px-2 pt-2">{t("common.fileLimitNote")}</Text>
        </If>
      </View>
    </View>
  );
}
