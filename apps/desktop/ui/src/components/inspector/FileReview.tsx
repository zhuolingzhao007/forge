import { Dialog } from "../../ui/overlays";
import { computed, effect, signal, Text, View } from "nsh";
import { DiffView, Editor } from "nsh/base";
import type { DiffViewRef, EditorDecoration, EditorRef } from "nsh/base";
import { Icon } from "ui-native";
import { addedLineNumbers, diffHunkCount, isDiffUsable, isNewFileDiff } from "../../lib/diff";
import { diffStats } from "../../lib/tools";
import { mergeChanges, uiToolsFromCalls } from "../../lib/turns";
import type { AppState } from "../../store";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { SwitchView } from "../../ui/MotionView";
import { FADE_IN } from "../../ui/motion";
import type { ChangeItem } from "../../types";
import { t } from "../../i18n";

/** The changed-file record for a path across the task's turns (last edit wins for diff). */
function findChange(s: AppState, path: string): ChangeItem | null {
  const turns = s.turns();
  for (let i = turns.length - 1; i >= 0; i -= 1) {
    const hit = turns[i].changes.find((c) => c.path === path);
    if (hit) return hit;
  }
  // Live run tools and team run tool calls are not chat turns; check both.
  const liveTools = s.live() ? s.live()!.tools : [];
  const liveUi = liveTools.map((t, i) => ({
    key: t.id || t.name + "-" + i,
    name: t.name,
    arg: t.arg,
    path: t.arg.split(" · ")[0],
    state: t.state,
    durationMs: t.durationMs,
    output: "",
    diff: "",
    error: "",
  }));
  const merged = mergeChanges([...liveUi, ...uiToolsFromCalls(s.toolCalls())], s.files());
  const hit = merged.find((c) => c.path === path);
  if (hit) return hit;
  return null;
}

/**
 * In-app read-only file review: diff view when the change has a usable unified
 * diff, otherwise the current file text in a read-only Editor with added lines
 * highlighted. Opened from the task overview file list or the project tree.
 */
export function FileReview(props: { s: AppState }) {
  const s = props.s;
  /** View choice and hunk index are scoped to the opened file; a new file starts on diff / 1. */
  const viewByPath = signal<Record<string, "diff" | "full">>({});
  const hunkByPath = signal<Record<string, number>>({});
  const diffRef = signal<DiffViewRef | undefined>();
  let editorInstance: EditorRef | undefined;
  let appliedTargetKey = "";
  const path = () => s.reviewPath();
  const change = () => (path() ? findChange(s, path() as string) : null);
  const diff = () => change()?.diff || "";
  const hasDiff = () => isDiffUsable(diff(), change()?.diffTruncated);
  const isNew = () => isNewFileDiff(diff());
  const hunkCount = () => diffHunkCount(diff());
  const stats = () => diffStats(diff());
  const content = () => s.reviewContent();
  const isPlain = () => change() === null;
  const view = (): "diff" | "full" => {
    if (s.reviewTarget()) return "full";
    const p = path();
    return (p && viewByPath()[p]) || "diff";
  };
  const hunkIndex = (): number => {
    const p = path();
    return (p && hunkByPath()[p]) || 0;
  };
  const setView = (v: "diff" | "full") => {
    const p = path();
    if (p) viewByPath.update((map) => ({ ...map, [p]: v }));
  };
  const badge = () => {
    const c = change();
    if (!c) return "";
    return isNewFileDiff(diff()) || c.tool === "write_file" ? "A" : "M";
  };
  /** Decorations for the full-file Editor: added lines get a row tint + gutter bar. */
  const decorations = computed<EditorDecoration[]>(() => {
    const text = content();
    // Added-line numbers are still meaningful on a truncated diff (the hunks kept so far).
    if (!text) return [];
    const lines = text.split("\n");
    const out: EditorDecoration[] = [];
    if (diff().includes("@@")) {
      const added = new Set(addedLineNumbers(diff()));
      for (let i = 0; i < lines.length; i += 1) {
        if (!added.has(i + 1)) continue;
        const line = lines[i];
        const end = line.length;
        out.push({
          range: { start: { line: i, column: 0 }, end: { line: i, column: end } },
          lineClass: "bg-success-weak",
          gutter: { class: "bg-success" },
        });
      }
    }
    const target = s.reviewTarget();
    if (target) {
      const maxLine = Math.max(1, lines.length);
      const start = Math.min(Math.max(1, target.line), maxLine) - 1;
      const end = Math.min(Math.max(target.endLine ?? target.line, start + 1), maxLine) - 1;
      out.push({
        range: { start: { line: start, column: 0 }, end: { line: end, column: lines[end]?.length ?? 0 } },
        lineClass: "bg-accent-weak",
      });
    }
    return out;
  });

  effect(() => {
    const currentPath = path();
    const target = s.reviewTarget();
    const text = content();
    if (!currentPath || !target || text === null || s.reviewLoading()) {
      if (!currentPath || !target) appliedTargetKey = "";
      return;
    }
    const key = `${currentPath}:${target.line}:${target.endLine ?? target.line}`;
    if (appliedTargetKey === key) return;
    const timer = setTimeout(() => {
      const ref = editorInstance;
      if (!ref) return;
      appliedTargetKey = key;
      const lines = text.split("\n");
      const maxLine = Math.max(1, lines.length);
      const start = Math.min(Math.max(1, target.line), maxLine) - 1;
      const end = Math.min(Math.max(target.endLine ?? target.line, start + 1), maxLine) - 1;
      ref.setSelections([{ anchor: { line: start, column: 0 }, head: { line: end, column: lines[end]?.length ?? 0 } }]);
      ref.revealLineAtTop(start);
    }, 0);
    return () => clearTimeout(timer);
  });
  const goHunk = (delta: number) => {
    const n = hunkCount();
    const p = path();
    if (n === 0 || !p) return;
    const next = (hunkIndex() + delta + n) % n;
    hunkByPath.update((map) => ({ ...map, [p]: next }));
    const ref = diffRef();
    if (ref) ref.goToHunk(next);
  };
  const openExt = () => {
    const p = path();
    if (p) void s.openReviewInEditor(p);
  };
  const close = () => s.closeFileReview();
  const errorText = () => s.reviewError();
  return (
    <Dialog
      open={path() !== null}
      role="dialog"
      accessibilityLabel={t("git.fileReview")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) close();
      }}
      onCancel={() => close()}
    >
      <View
        class="fixed inset-0"
        style={{ backgroundColor: "rgba(16,24,40,0.35)" }}
        onPress={() => close()}
      />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          class="flex-col overflow-hidden rounded-[12px] border border-border bg-surface"
          style={{
            width: "94%",
            maxWidth: 1120,
            height: "88%",
            maxHeight: "90%",
            boxShadow: "0 8px 24px rgba(16,24,40,0.16), 0 2px 6px rgba(16,24,40,0.08)",
          }}
        >
          <View class="flex-row items-center gap-2 border-b border-border px-3 py-2" style={{ flexShrink: 0 }}>
            <If when={badge() !== ""}>
              <View class={badge() === "A" ? "rounded-[4px] bg-success-weak px-[5px] py-[1px]" : "rounded-[4px] bg-accent-weak px-[5px] py-[1px]"}>
                <Text class={badge() === "A" ? "text-success" : "text-accent"} style={{ fontSize: 10, fontWeight: 650 }}>
                  {badge()}
                </Text>
              </View>
            </If>
            <View class="flex-col" style={{ minWidth: 0, flexShrink: 1 }}>
              <Text class="font-mono text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>
                {path() || ""}
              </Text>
              <Text class="font-mono text-[10.5px] text-faint truncate">
                {(s.project()?.name || "") + " / " + (path() || "")}
              </Text>
            </View>
            <If when={!isPlain() && hasDiff()}>
              <View class="flex-row items-center gap-1.5" style={{ flexShrink: 0 }}>
                <Text class="font-mono text-[11px] text-success">+{stats().add}</Text>
                <Text class="font-mono text-[11px] text-danger">−{stats().del}</Text>
              </View>
            </If>
            <If when={isNew()}>
              <Chip label={t("git.newFile")} tone="success" />
            </If>
            <View class="flex-1" />
            <If when={hasDiff() && !isNew()}>
              <View class="flex-row items-center gap-[2px] rounded-[8px] border border-border bg-surface-2 p-[2px]" style={{ flexShrink: 0 }}>
                <Btn
                  variant="item"
                  active={view() === "diff"}
                  onPress={() => setView("diff")}
                  testID="review-view-diff"
                  style={{ paddingLeft: 8, paddingRight: 8, paddingTop: 4, paddingBottom: 4 }}
                >
                  <Icon name="list" size={12} />
                  <Text class="text-[11.5px]">{t("git.diff")}</Text>
                </Btn>
                <Btn
                  variant="item"
                  active={view() === "full"}
                  onPress={() => setView("full")}
                  testID="review-view-full"
                  style={{ paddingLeft: 8, paddingRight: 8, paddingTop: 4, paddingBottom: 4 }}
                >
                  <Icon name="file" size={12} />
                  <Text class="text-[11.5px]">{t("common.fullText")}</Text>
                </Btn>
              </View>
            </If>
            <If when={hasDiff() && !isNew() && view() === "diff"}>
              <View class="flex-row items-center gap-[2px]" style={{ flexShrink: 0 }}>
                <IconBtn
                  variant="icon-sm"
                  name="chevron-up"
                  label={t("action.previousChange")}
                  size={14}
                  onPress={() => goHunk(-1)}
                  testID="review-prev-hunk"
                />
                <Text class="font-mono text-[11px] text-muted-foreground px-1">
                  {`${hunkCount() > 0 ? hunkIndex() + 1 : 0} / ${hunkCount()}`}
                </Text>
                <IconBtn
                  variant="icon-sm"
                  name="chevron-down"
                  label={t("action.nextChange")}
                  size={14}
                  onPress={() => goHunk(1)}
                  testID="review-next-hunk"
                />
              </View>
            </If>
            <IconBtn
              variant="icon-sm"
              name="square-pen"
              label={t("action.openInDefaultEditorLabel")}
              size={14}
              onPress={openExt}
              testID="review-open-editor"
            />
            <IconBtn
              variant="icon-sm"
              name="x"
              label={t("common.close")}
              size={14}
              onPress={close}
              testID="review-close"
            />
          </View>
          <If when={change()?.diffTruncated || s.reviewTruncated() || (!isPlain() && !hasDiff())}>
            <View class="flex-row items-center gap-2 border-b border-border bg-warning-weak px-3 py-[7px]" style={{ flexShrink: 0 }}>
              <Text class="text-[11.5px] text-warning flex-1">
                {s.reviewTruncated()
                  ? t("project.fileTooLargeHint")
                  : change()?.diffTruncated
                    ? t("git.diffTooLargeDesc")
                    : t("git.diffUnavailableNote")}
              </Text>
              <Btn variant="pill" onPress={openExt} testID="review-banner-open">
                <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>{t("action.openInDefaultEditorLabel")}</Text>
              </Btn>
            </View>
          </If>
          <View class="flex-1" style={{ minHeight: 0 }}>
            <If when={s.reviewLoading()}>
              <View class="flex-1 items-center justify-center">
                <Text class="text-[12px] text-muted-foreground">{t("status.readingFile")}</Text>
              </View>
            </If>
            <If when={!s.reviewLoading() && errorText() !== ""}>
              <View class="flex-1 items-center justify-center gap-2 px-4">
                <Text class="text-[12.5px] text-danger text-center">{errorText()}</Text>
                <View class="flex-row gap-2">
                  <Btn variant="pill" onPress={() => { const p = path(); if (p) void s.openFileReview(p); }}>
                    <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.retry")}</Text>
                  </Btn>
                  <Btn variant="pill" onPress={openExt}>
                    <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.openInDefaultEditorLabel")}</Text>
                  </Btn>
                </View>
              </View>
            </If>
            <If when={!s.reviewLoading() && errorText() === "" && s.reviewBinary()}>
              <View class="flex-1 items-center justify-center gap-2 px-4">
                <Text class="text-[12.5px] text-muted-foreground">{t("common.binaryPreviewNote")}</Text>
                <Btn variant="pill" onPress={openExt}>
                  <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("action.openInDefaultEditorLabel")}</Text>
                </Btn>
              </View>
            </If>
            <If when={!s.reviewLoading() && errorText() === "" && !s.reviewBinary()}>
              <SwitchView
                identity={hasDiff() && view() === "diff" && !isNew() ? "diff" : "editor"}
                preset={FADE_IN}
                class="flex-1"
                style={{ minHeight: 0 }}
              >
                <If when={hasDiff() && view() === "diff" && !isNew()}>
                  <DiffView
                    ref={diffRef}
                    patch={diff()}
                    layout="unified"
                    inline="word"
                    contextLines={3}
                    language={languageOf(path() || "")}
                    fontSize={12}
                    lineHeight={20}
                    class="flex-1"
                    testID="review-diff"
                  />
                </If>
                <If when={!(hasDiff() && view() === "diff" && !isNew())}>
                  <Editor
                    ref={(r: EditorRef) => { editorInstance = r; }}
                    value={content() ?? ""}
                    readOnly={true}
                    language={languageOf(path() || "")}
                    lineNumbers={true}
                    fontSize={12}
                    lineHeight={20}
                    decorations={decorations()}
                    class="flex-1"
                    testID="review-editor"
                  />
                </If>
              </SwitchView>
            </If>
          </View>
          <View class="flex-row items-center gap-3 border-t border-border bg-surface-2 px-3 py-[6px]" style={{ flexShrink: 0 }}>
            <If when={hasDiff() && view() === "diff"}>
              <View class="flex-row items-center gap-1.5">
                <View class="bg-success" style={{ width: 8, height: 8, borderRadius: 2 }} />
                <Text class="text-[11px] text-muted-foreground">{t("status.added")}</Text>
              </View>
              <View class="flex-row items-center gap-1.5">
                <View class="bg-danger" style={{ width: 8, height: 8, borderRadius: 2 }} />
                <Text class="text-[11px] text-muted-foreground">{t("action.delete")}</Text>
              </View>
            </If>
            <If when={!(hasDiff() && view() === "diff")}>
              <If when={isPlain()}>
                <Text class="text-[11px] text-muted-foreground">{t("git.unmodifiedFile")}</Text>
              </If>
              <If when={!isPlain()}>
                <View class="flex-row items-center gap-1.5">
                  <View class="bg-success-weak border border-success" style={{ width: 8, height: 8, borderRadius: 2 }} />
                  <Text class="text-[11px] text-muted-foreground">{t("git.addedLines")}</Text>
                </View>
              </If>
            </If>
            <View class="flex-1" />
            <Text class="text-[11px] text-faint">
              {t("common.readOnlyLines", { count: content() ? content()!.split("\n").length : 0 })}
            </Text>
          </View>
        </View>
      </View>
    </Dialog>
  );
}

/** Maps a workspace-relative path to an NSH Editor/DiffView language name. */
function languageOf(path: string): string {
  const base = path.split("/").pop() || path;
  if (base === "Makefile" || base.startsWith("Makefile.")) return "makefile";
  if (base === "Dockerfile" || base.startsWith("Dockerfile.")) return "dockerfile";
  const dot = base.lastIndexOf(".");
  if (dot <= 0) return "";
  return base.slice(dot + 1).toLowerCase();
}
