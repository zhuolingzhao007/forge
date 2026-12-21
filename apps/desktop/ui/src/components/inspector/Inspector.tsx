import { computed, Scroll, Text, View } from "nsh";
import type { JSX } from "nsh";
import { Icon } from "ui-native";
import { isNewFileDiff } from "../../lib/diff";
import { buildFileTree, defaultExpanded, visibleTreeRows } from "../../lib/fileTree";
import { mergeChanges, uiToolsFromCalls } from "../../lib/turns";
import type { AppState } from "../../store";
import { formatCost, formatDuration, formatTokens } from "../../ui/format";
import { buildInspectorModel, type AcceptanceItem, type ContextChip, type FileRow, type ToolUsage } from "./presenter";

function Section(props: { title: string; extra?: string; children?: JSX.Element }) {
  return (
    <View class="flex-col border-t border-border px-3.5 py-2.5">
      <View class="flex-row items-center gap-1.5 mb-2">
        <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
          {props.title}
        </Text>
        <If when={!!props.extra && props.extra !== ""}>
          <Text class="text-faint" style={{ fontSize: 11 }}>{props.extra || ""}</Text>
        </If>
      </View>
      {props.children}
    </View>
  );
}

function Metric(props: { value: () => string; label: string }) {
  return (
    <View class="flex-col gap-[1px] rounded-[8px] border border-border bg-surface-2 px-[9px] py-[7px]">
      <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{props.value()}</Text>
      <Text class="text-[11px] text-muted-foreground">{props.label}</Text>
    </View>
  );
}

function CriterionRow(props: { item: () => AcceptanceItem }) {
  const state = () => props.item().state;
  return (
    <View class="flex-row items-start gap-2">
      <View
        class={
          "items-center justify-center rounded-full " +
          (state() === "done"
            ? "bg-success border border-success"
            : state() === "fail"
              ? "bg-danger border border-danger"
              : state() === "active"
                ? "bg-accent-weak border border-primary"
                : "border-[1.5px] border-border-strong")
        }
        style={{ width: 16, height: 16, flexShrink: 0, marginTop: 1 }}
      >
        <If when={state() === "done"}>
          <View class="text-primary-foreground">
            <Icon name="check" size={10} />
          </View>
        </If>
        <If when={state() === "fail"}>
          <View class="text-primary-foreground">
            <Icon name="x" size={10} />
          </View>
        </If>
        <If when={state() === "active"}>
          <View class="rounded-full bg-primary" style={{ width: 6, height: 6 }} />
        </If>
      </View>
      <View class="flex-1 flex-col" style={{ minWidth: 0 }}>
        <Text class="text-[11px] text-faint font-mono">{props.item().id}</Text>
        <Text
          class={
            "text-[12px] " +
            (state() === "pending" ? "text-faint" : state() === "fail" ? "text-danger" : "text-foreground")
          }
          style={{ lineHeight: 17.5 }}
        >
          {props.item().description}
        </Text>
      </View>
    </View>
  );
}

function FileRowView(props: { file: () => FileRow; selected: () => boolean; onPress: () => void }) {
  return (
    <View
      class={
        "flex-row items-center gap-[7px] rounded-[6px] px-1.5 py-[5px] transition duration-150 " +
        (props.selected() ? "bg-accent-weak" : "hover:bg-surface-2")
      }
      role="button"
      accessibilityLabel={`查看文件 ${props.file().path}`}
      onPress={props.onPress}
    >
      <View
        class={
          "rounded-[4px] px-[5px] py-[1px] " +
          (props.file().tool === "write_file" ? "bg-success-weak" : "bg-accent-weak")
        }
      >
        <Text
          class={props.file().tool === "write_file" ? "text-success" : "text-accent"}
          style={{ fontSize: 10, fontWeight: 550 }}
        >
          {props.file().tool === "write_file" ? "A" : "M"}
        </Text>
      </View>
      <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{props.file().path}</Text>
      <If when={props.file().add > 0 || props.file().del > 0}>
        <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
          <Text class="font-mono text-[10.5px] text-success">+{props.file().add}</Text>
          <Text class="font-mono text-[10.5px] text-danger">−{props.file().del}</Text>
        </View>
      </If>
    </View>
  );
}

function ToolUsageRow(props: { tool: () => ToolUsage }) {
  return (
    <View class="flex-row items-center gap-2 py-[3px]">
      <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{props.tool().name}</Text>
      <If when={props.tool().failed > 0}>
        <Text class="font-mono text-[10.5px] text-danger">{props.tool().failed} 失败</Text>
      </If>
      <Text class="font-mono text-[10.5px] text-muted-foreground">×{props.tool().count}</Text>
    </View>
  );
}

function ContextChipView(props: { chip: () => ContextChip }) {
  return (
    <View class="flex-row items-center gap-1.5 rounded-[6px] border border-border bg-surface-2 px-2 h-[24px]">
      <View class="text-accent">
        <Icon name={props.chip().kind === "skill" ? "book-open" : "git-branch"} size={12} />
      </View>
      <Text class="text-[11px] text-foreground">{props.chip().name}</Text>
      <Text class="text-faint" style={{ fontSize: 9.5 }}>
        {props.chip().kind === "skill" ? "SKILL" : props.chip().count > 0 ? `×${props.chip().count}` : "CODEGRAPH"}
      </Text>
    </View>
  );
}

/** Tree row for the project tree tab: folders toggle, files open the review overlay. */
function TreeRow(props: { node: () => { name: string; path: string; dir: boolean; children: unknown[] }; depth: () => number; expanded: () => boolean; isChanged: () => string | null; selected: () => boolean; onToggle: () => void; onOpen: () => void }) {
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
        class={"font-mono text-[11.5px] flex-1 truncate " + (props.node().dir ? "text-foreground" : "text-foreground")}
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

export function Inspector(props: { state: AppState }) {
  const s = props.state;
  const model = computed(() =>
    buildInspectorModel({
      teamRun: s.teamRun(),
      live: s.live(),
      busy: s.busy(),
      selectedRun: s.selectedRun(),
      runMeta: s.runMeta(),
      turns: s.turns(),
      teamChanges: mergeChanges(uiToolsFromCalls(s.toolCalls()), s.files()),
      report: s.report(),
      verification: s.verification(),
      files: s.files(),
      usage: s.usage(),
      plan: s.plan(),
    })
  );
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
    const row = model().files.find((f) => f.path === path);
    if (row) return row.tool === "write_file" ? "A" : "M";
    const merged = mergeChanges(uiToolsFromCalls(s.toolCalls()), s.files());
    const hit = merged.find((c) => c.path === path);
    if (!hit) return null;
    return isNewFileDiff(hit.diff) || hit.tool === "write_file" ? "A" : "M";
  };
  return (
    <View
      class="flex-col border-l border-border bg-surface w-[320px] max-[1100px]:hidden"
      style={{ flexShrink: 0, minHeight: 0 }}
    >
      <View class="flex-row items-center gap-1 border-b border-border px-2.5 py-2" style={{ flexShrink: 0 }}>
        <View
          class={
            "flex-1 flex-row items-center justify-center gap-1.5 h-[28px] rounded-[7px] transition duration-150 " +
            (s.inspectorTab() === "overview" ? "bg-accent-weak" : "hover:bg-surface-2")
          }
          role="button"
          accessibilityLabel="任务概览"
          onPress={() => s.selectInspectorTab("overview")}
          testID="inspector-tab-overview"
        >
          <Text
            class={s.inspectorTab() === "overview" ? "text-accent text-[12px]" : "text-muted-foreground text-[12px]"}
            style={{ fontWeight: s.inspectorTab() === "overview" ? 600 : 500 }}
          >
            任务概览
          </Text>
        </View>
        <View
          class={
            "flex-1 flex-row items-center justify-center gap-1.5 h-[28px] rounded-[7px] transition duration-150 " +
            (s.inspectorTab() === "tree" ? "bg-accent-weak" : "hover:bg-surface-2")
          }
          role="button"
          accessibilityLabel="项目目录"
          onPress={() => s.selectInspectorTab("tree")}
          testID="inspector-tab-tree"
        >
          <Icon name="folder" size={13} />
          <Text
            class={s.inspectorTab() === "tree" ? "text-accent text-[12px]" : "text-muted-foreground text-[12px]"}
            style={{ fontWeight: s.inspectorTab() === "tree" ? 600 : 500 }}
          >
            项目目录
          </Text>
        </View>
      </View>

      <If when={s.inspectorTab() === "overview"}>
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col">
            <If when={!model().hasRun}>
              <View class="flex-col items-center gap-1.5 px-4 py-8">
                <View class="text-faint">
                  <Icon name="list" size={24} />
                </View>
                <Text class="text-[12px] text-muted-foreground text-center" style={{ lineHeight: 19 }}>
                  发送任务后，这里会显示计划验收、本任务用量与修改文件。
                </Text>
              </View>
            </If>
            <If when={model().criteria.length > 0}>
              <Section title="计划与验收">
                <View class="flex-col gap-2">
                  <Each of={model().criteria} key={(item) => item.id}>
                    {(item) => <CriterionRow item={() => item()} />}
                  </Each>
                </View>
              </Section>
            </If>
            <If when={model().hasRun}>
              <Section title="本任务用量">
                <View class="grid grid-cols-2 gap-2">
                  <Metric value={() => formatDuration(model().durationMs)} label="实际耗时" />
                  <Metric value={() => formatTokens(model().tokenCount)} label="Tokens" />
                  <Metric value={() => String(model().toolCount)} label="工具调用" />
                  <Metric value={() => formatCost(model().costUsd)} label="费用" />
                </View>
              </Section>
              <Section title="修改文件" extra={model().fileCount > 0 ? `${model().fileCount} 个` : ""}>
                <If when={model().files.length === 0}>
                  <Text class="text-[12px] text-muted-foreground">暂无修改</Text>
                </If>
                <Each of={model().files} key={(f) => f.path}>
                  {(f) => (
                    <FileRowView
                      file={() => f()}
                      selected={() => s.reviewPath() === f().path}
                      onPress={() => void s.openFileReview(f().path)}
                    />
                  )}
                </Each>
              </Section>
              <If when={model().tools.length > 0}>
                <Section title="调用过的工具">
                  <View class="flex-col">
                    <Each of={model().tools} key={(t) => t.name}>
                      {(t) => <ToolUsageRow tool={() => t()} />}
                    </Each>
                  </View>
                </Section>
              </If>
              <If when={model().contexts.length > 0}>
                <Section title="启用的 Skill / Codegraph">
                  <View class="flex-row flex-wrap gap-1.5">
                    <Each of={model().contexts} key={(c) => c.kind + ":" + c.name}>
                      {(c) => <ContextChipView chip={() => c()} />}
                    </Each>
                  </View>
                  <Text class="text-[11px] text-faint mt-1.5" style={{ lineHeight: 16 }}>
                    Skill 来自运行配置或团队任务；Codegraph 为本次实际调用过的工程上下文工具。
                  </Text>
                </Section>
              </If>
            </If>
          </View>
        </Scroll>
      </If>

      <If when={s.inspectorTab() === "tree"}>
        <Scroll class="flex-1" style={{ minHeight: 0 }}>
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
        </Scroll>
      </If>
    </View>
  );
}
