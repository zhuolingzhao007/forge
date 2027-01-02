import { computed, effect, keymap, Scroll, signal, Text, token, View } from "nsh";
import type { InputRef, PasteEvent, ScrollRef, Signal } from "nsh";
import { NativeInput } from "../ui/input";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { MAX_ATTACHMENT_BYTES } from "../lib/attachments";
import { fileMention, symbolMention } from "../lib/mentions";
import type { ChatAttachment } from "../types";
import { PendingAttachmentTile } from "../ui/attachments";
import { Btn, Chip } from "../ui/primitives";
import { ApprovalPolicyPopover } from "./ApprovalPolicyPopover";
import { ModelPopover } from "./ModelPopover";
import { ProjectPopover } from "./ProjectPopover";
import { ChoicePopover, OptionRow } from "../ui/choice";
import { THINKING_LEVELS } from "../lib/options";
import { thinkingLevelLabel } from "../ui/format";
import { AnimatedIcon, EntryView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN, COLOR_MOTION_CLASS } from "../ui/motion";
import { Disclosure } from "../ui/Disclosure";
import { createEntryTracker } from "../ui/motionEntry";
import { t } from "../i18n";
import { CONVERSATION_COLUMN_WIDTH } from "../lib/conversationLayout";

export type ComposerAttachmentSource = {
  list: () => ChatAttachment[];
  remove: (id: string) => void;
  pickFiles: () => Promise<void>;
  pickImages: () => Promise<void>;
  pasteClipboard: (insertText: (text: string) => void) => Promise<void>;
  handlePaste: (event: PasteEvent, insertText: (text: string) => void) => void;
};

type DraftSegment = { text: string; highlight: boolean };

/** Splits the draft into plain text and `/command` or `/skill-id` tokens. */
export function draftHighlightSegments(text: string): DraftSegment[] {
  const out: DraftSegment[] = [];
  const pattern = /(^|\s)(\/[A-Za-z0-9_-]+)/g;
  let last = 0;
  let match: RegExpExecArray | null;
  while ((match = pattern.exec(text)) !== null) {
    const tokenStart = match.index + match[1].length;
    if (tokenStart > last) out.push({ text: text.slice(last, tokenStart), highlight: false });
    out.push({ text: match[2], highlight: true });
    last = tokenStart + match[2].length;
  }
  if (last < text.length) out.push({ text: text.slice(last), highlight: false });
  return out.length > 0 ? out : [{ text, highlight: false }];
}

/** Paints the draft's slash tokens while the native input keeps the caret and editing behavior. */
function HighlightedDraft(props: { text: () => string }) {
  return (
    <Text class="text-[13.5px]" style={{ lineHeight: 21.5, color: token("foreground") }}>
      <Each of={draftHighlightSegments(props.text())} key={(seg, index) => String(index)}>
        {(seg) => (
          <Text
            style={{
              color: seg().highlight ? token("accent") : token("foreground"),
              backgroundColor: seg().highlight ? token("accent-weak") : "transparent",
              borderRadius: 4,
            }}
          >
            {seg().text}
          </Text>
        )}
      </Each>
    </Text>
  );
}

/** Shared composer used by chat and team: attachments, per-conversation context footer, send/stop state. */
export function Composer(props: {
  s: AppState;
  draft: () => string;
  onDraftChange: (value: string) => void;
  inputRef: Signal<InputRef | undefined>;
  placeholder: string;
  submitLabel?: string;
  submitIcon?: string;
  busy: () => boolean;
  canStop?: boolean;
  busyLabel?: string;
  onSend: () => void;
  /** When set, Enter / the 追问 button queues the draft while busy instead of being ignored. */
  onQueue?: () => void;
  onStop?: () => void;
  /** Whether `/` opens the command/skill palette (default true). */
  enableSlash?: boolean;
  model: () => string;
  onModelChange: (v: string) => void;
  agent?: () => string;
  onAgentChange?: (v: string) => void;
  thinking: () => string;
  onThinkingChange: (v: string) => void;
  policy: () => string;
  onPolicyChange: (v: string) => void;
  locked: () => boolean;
  attachments: ComposerAttachmentSource;
  idPrefix?: string;
  extraFooterActions?: () => import("nsh").JSX.Element;
  /** Once a conversation has started its project is fixed: render a static chip instead of the switcher. */
  projectFixed?: () => boolean;
  /** Fixed role lane: pin this role label and hide generic agent preset options. */
  fixedAgentLabel?: () => string | null;
}) {
  const s = props.s;
  const prefix = () => props.idPrefix || "";
  const trackAttachments = createEntryTracker(prefix(), props.attachments.list().map((a) => a.id));
  const attachmentEntries = computed(() => {
    const list = props.attachments.list();
    return { list, added: trackAttachments(prefix(), list.map((a) => a.id)) };
  });
  const projectOpen = signal(false);
  const footerMenu = signal<"attach" | "more" | null>(null);
  const modelOpen = signal(false);
  const policyOpen = signal(false);
  const selection = signal(0);
  const composing = signal(false);
  const slashIndex = signal(0);
  const slashDismissed = signal(false);
  const slashScroll = signal<ScrollRef>();
  let lastMentionKey: string | null = null;
  let lastSlashQuery: string | null = null;
  let lastSlashActive = -1;
  let slashEnterConsumed = false;

  const mentionRef = (): { start: number; end: number; query: string } | null => {
    const value = props.draft();
    const caret = Math.min(selection(), value.length);
    const before = value.slice(0, caret);
    const at = before.lastIndexOf("@");
    if (at < 0) return null;
    if (at > 0 && !/\s/.test(before[at - 1])) return null;
    const fragment = before.slice(at + 1);
    if (fragment.length > 60 || /\s/.test(fragment)) return null;
    return { start: at, end: caret, query: fragment };
  };
  const mentionVisible = () => !!mentionRef() && s.project() !== null && !props.locked();
  const mentionQueryText = () => mentionRef()?.query || "";
  const mentionResults = () => s.mentionResults();
  const insertMention = (token: string) => {
    const ref = mentionRef();
    if (!ref) return;
    const value = props.draft();
    const insert = "@" + token + " ";
    const next = value.slice(0, ref.start) + insert + value.slice(ref.end);
    props.onDraftChange(next);
    const pos = ref.start + insert.length;
    selection.set(pos);
    setTimeout(() => {
      const input = props.inputRef();
      if (input) input.setSelection(pos);
    }, 0);
    s.clearMentions();
  };

  effect(() => {
    const ref = mentionRef();
    const project = s.project();
    const key = ref && project && !props.locked() ? JSON.stringify([project.id, project.root, ref.query]) : null;
    if (key === lastMentionKey) return;
    const timer = setTimeout(() => {
      lastMentionKey = key;
      if (key && project && ref) s.searchMentions(project, ref.query);
      else s.clearMentions();
    }, 0);
    return () => clearTimeout(timer);
  });

  const slashRef = (): { start: number; end: number; query: string } | null => {
    const value = props.draft();
    const caret = Math.min(selection(), value.length);
    const before = value.slice(0, caret);
    const at = before.lastIndexOf("/");
    if (at < 0) return null;
    if (at > 0 && !/\s/.test(before[at - 1])) return null;
    const fragment = before.slice(at + 1);
    if (fragment.length > 40 || /\s/.test(fragment)) return null;
    return { start: at, end: caret, query: fragment };
  };
  const slashVisible = () =>
    !!slashRef() && !mentionRef() && !slashDismissed() && !props.locked() && props.enableSlash !== false;
  const usedSlashTokens = (ref: { start: number; end: number }): Set<string> => {
    const used = new Set<string>();
    const value = props.draft();
    const pattern = /(^|\s)\/([A-Za-z0-9_-]+)/g;
    let match: RegExpExecArray | null;
    while ((match = pattern.exec(value)) !== null) {
      const tokenStart = match.index + match[1].length;
      const tokenEnd = tokenStart + 1 + match[2].length;
      if (tokenStart >= ref.start && tokenEnd <= ref.end) continue;
      used.add(match[2]);
    }
    return used;
  };
  const slashItems = (): { kind: "command" | "skill"; id: string; label: string; desc: string; manual?: boolean }[] => {
    const ref = slashRef();
    if (!ref || props.enableSlash === false) return [];
    const q = ref.query.toLowerCase();
    const used = usedSlashTokens(ref);
    const commands = [
      { kind: "command" as const, id: "compact", label: "/compact", desc: t("chat.compactContext") },
      { kind: "command" as const, id: "new", label: "/new", desc: t("chat.createChatTask") },
      { kind: "command" as const, id: "stop", label: "/stop", desc: t("action.stopCurrentTask") },
    ].filter((c) => !used.has(c.id) && (c.id.includes(q) || c.desc.toLowerCase().includes(q)));
    const skills = s
      .skills()
      .filter(
        (skill) =>
          !used.has(skill.id) &&
          (skill.id.toLowerCase().includes(q) || (skill.description || "").toLowerCase().includes(q)),
      )
      .map((skill) => ({
        kind: "skill" as const,
        id: skill.id,
        label: "/" + skill.id,
        desc: skill.description || (skill.manual ? t("skills.manualTriggerOnly") : t("skills.autoSkill")),
        manual: skill.manual === true,
      }));
    return [...commands, ...skills];
  };
  const activeSlashIndex = () => {
    const length = slashItems().length;
    if (length === 0) return 0;
    return Math.min(Math.max(slashIndex(), 0), length - 1);
  };
  const moveSlash = (delta: number) => {
    const items = slashItems();
    if (items.length === 0) return;
    const next = (activeSlashIndex() + delta + items.length) % items.length;
    slashIndex.set(next);
  };
  const insertSlashToken = (token: string) => {
    const ref = slashRef();
    if (!ref) return;
    const value = props.draft();
    const insert = token + " ";
    const next = value.slice(0, ref.start) + insert + value.slice(ref.end);
    props.onDraftChange(next);
    const pos = ref.start + insert.length;
    selection.set(pos);
    slashDismissed.set(false);
    setTimeout(() => {
      const input = props.inputRef();
      if (input) input.setSelection(pos);
    }, 0);
  };
  const insertSlashItem = (item: { kind: "command" | "skill"; id: string; label: string }) => {
    insertSlashToken(item.label);
  };
  const insertActiveSlash = () => {
    const items = slashItems();
    if (items.length === 0) return;
    insertSlashItem(items[activeSlashIndex()]);
  };
  const submit = () => {
    if (props.busy()) {
      if (canQueue() && props.onQueue) props.onQueue();
      return;
    }
    if (canSend()) props.onSend();
  };

  effect(() => {
    const ref = slashRef();
    const query = ref ? ref.query : null;
    if (query !== lastSlashQuery) {
      lastSlashQuery = query;
      slashIndex.set(0);
    }
  });
  effect(() => {
    if (!slashVisible()) return;
    return keymap.bind(
      {
        up: () => moveSlash(-1),
        down: () => moveSlash(1),
        tab: () => insertActiveSlash(),
        enter: () => {
          slashEnterConsumed = true;
          insertActiveSlash();
          setTimeout(() => {
            slashEnterConsumed = false;
          }, 0);
        },
        escape: () => slashDismissed.set(true),
      },
      { when: "always" },
    );
  });
  effect(() => {
    if (!slashVisible()) {
      lastSlashActive = -1;
      return;
    }
    const idx = activeSlashIndex();
    if (idx !== lastSlashActive) {
      lastSlashActive = idx;
      const scroll = slashScroll();
      if (scroll) scroll.scrollTo({ y: Math.max(0, idx - 2) * 32, animated: false });
    }
  });

  const insertPastedText = (text: string) => {
    const ref = props.inputRef();
    if (ref) ref.insertText(text);
    else props.onDraftChange(props.draft() + text);
  };

  const onPaste = (e: PasteEvent) => {
    props.attachments.handlePaste(e, insertPastedText);
  };

  const canSend = () =>
    !props.busy() && (props.draft().trim() !== "" || props.attachments.list().length > 0);
  const canQueue = () =>
    !!props.onQueue && (props.draft().trim() !== "" || props.attachments.list().length > 0);
  const selectorsDisabled = () => props.locked() || props.busy();
  const attachDisabled = () => props.locked() || props.busy();
  const agentValue = () => (props.agent ? props.agent() : "auto");
  const fixedAgent = () => props.fixedAgentLabel?.() ?? null;
  const changeAgent = (v: string) => { props.onAgentChange?.(v); };
  effect(() => {
    const current = footerMenu();
    if ((current === "attach" && attachDisabled()) || (current === "more" && selectorsDisabled())) {
      const timer = setTimeout(() => footerMenu.set(null), 0);
      return () => clearTimeout(timer);
    }
  });

  return (
    <View class="items-center" style={{ flexShrink: 0, paddingLeft: 16, paddingRight: 16, paddingTop: 8, paddingBottom: 14 }}>
      <View
        class={`flex-col rounded-[16px] border border-border-strong bg-surface overflow-hidden ${COLOR_MOTION_CLASS} focus-within:border-primary`}
        style={{
          width: "100%",
          maxWidth: CONVERSATION_COLUMN_WIDTH,
          boxShadow: "0 10px 30px rgba(16,24,40,0.08), 0 1px 3px rgba(16,24,40,0.05)",
        }}
      >
        <Disclosure open={attachmentEntries().list.length > 0} testID={prefix() + "attachment-reveal"} content={
          <View class="flex-row flex-wrap gap-2 px-3.5 pt-3">
            <Each of={attachmentEntries().list} key={(a) => a.id}>
              {(att, index) => (
                <EntryView enabled={attachmentEntries().added.has(att().id)} preset={CARD_IN} delay={index() * 35}>
                  <PendingAttachmentTile att={() => att()} onRemove={() => props.attachments.remove(att().id)} />
                </EntryView>
              )}
            </Each>
          </View>
        } />

        <If when={mentionVisible()}>
          <EntryView preset={DETAIL_IN} class="flex-col border-b border-border bg-surface px-2.5 py-1.5">
            <View class="flex-row items-center gap-1.5 pb-1">
              <View class="text-accent">
                <Icon name="search" size={12} />
              </View>
              <Text class="text-[11px] text-faint">{t("chat.insertReferenceHint", { q: mentionQueryText() })}</Text>
            </View>
            <Scroll class="flex-col" style={{ maxHeight: 170 }}>
              <Each of={mentionResults().files.slice(0, 6)} key={(f) => "file:" + f.path}>
                {(file) => (
                  <Btn variant="item" onPress={() => insertMention(fileMention(file().path))} testID={"mention-file-" + file().path}>
                    <Icon name="file" size={12} />
                    <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{file().path}</Text>
                    <Text class="text-[10px] text-faint">{t("common.file")}</Text>
                  </Btn>
                )}
              </Each>
              <Each
                of={mentionResults().symbols.slice(0, 6)}
                key={(sym) => "sym:" + sym.path + ":" + sym.line + ":" + sym.name}
              >
                {(sym) => (
                  <Btn variant="item" onPress={() => insertMention(symbolMention(sym()))} testID={"mention-symbol-" + symbolMention(sym())}>
                    <Icon name="search" size={12} />
                    <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate">{sym().name}</Text>
                    <Text class="font-mono text-[10px] text-faint truncate">
                      {sym().path}:{sym().line}
                    </Text>
                  </Btn>
                )}
              </Each>
              <If when={mentionResults().files.length === 0 && mentionResults().symbols.length === 0}>
                <Text class="text-[11.5px] text-muted-foreground px-1 py-1">
                  {mentionQueryText() ? t("graph.noMatchingSymbols") : t("graph.filterSymbolPlaceholder")}
                </Text>
              </If>
            </Scroll>
          </EntryView>
        </If>

        <If when={slashVisible()}>
          <EntryView preset={DETAIL_IN} class="flex-col border-b border-accent bg-surface px-2.5 py-1.5">
            <View class="flex-row items-center gap-1.5 pb-1">
              <View class="text-accent">
                <Icon name="terminal" size={12} />
              </View>
              <Text class="text-[11.5px] text-accent" style={{ fontWeight: 650 }}>{t("skills.commandsAndSkills")}</Text>
              <Text class="text-[10.5px] text-faint flex-1 truncate">
                {slashItems().length > 0 ? `${activeSlashIndex() + 1}/${slashItems().length} · ` : ""}
                {t("composer.suggestionKeyHint")}
              </Text>
            </View>
            <Scroll ref={slashScroll} class="flex-col" style={{ maxHeight: 190 }}>
              <Each of={slashItems()} key={(item) => item.kind + ":" + item.id}>
                {(item, index) => (
                  <Btn
                    variant="item"
                    active={slashVisible() && activeSlashIndex() === index()}
                    onPress={() => insertSlashItem(item())}
                    testID={"slash-item-" + item().kind + "-" + item().id}
                  >
                    <Icon name={item().kind === "skill" ? "sparkles" : "terminal"} size={12} />
                    <Text class="font-mono text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                      {item().label}
                    </Text>
                    <If when={!!item().manual}>
                      <Chip label={t("settings.autonomy.manualOnly")} tone="warning" />
                    </If>
                    <Text class="text-[11px] text-muted-foreground flex-1 truncate">{item().desc}</Text>
                  </Btn>
                )}
              </Each>
              <If when={slashItems().length === 0}>
                <Text class="text-[11.5px] text-muted-foreground px-1 py-1">{t("composer.noMatchingCommands")}</Text>
              </If>
            </Scroll>
          </EntryView>
        </If>

        <View class="px-[15px] pt-[9px] pb-0.5">
          <View class="relative">
            <If when={props.draft() !== "" && !composing()}>
              <View
                class="absolute left-0 right-0 top-0"
                style={{ pointerEvents: "none", paddingVertical: 2 }}
              >
                <HighlightedDraft text={() => props.draft()} />
              </View>
            </If>
            <NativeInput
              variant="plain"
              ref={props.inputRef}
              value={props.draft()}
              onChange={(e) => {
                if (slashDismissed()) slashDismissed.set(false);
                props.onDraftChange(e.value);
              }}
              onCompositionChange={(e) => composing.set(e.composing)}
              onSelectionChange={(e) => {
                selection.set(e.start);
                if (slashDismissed()) slashDismissed.set(false);
              }}
              onSubmit={() => {
                if (slashEnterConsumed) {
                  slashEnterConsumed = false;
                  return;
                }
                if (slashVisible()) {
                  insertActiveSlash();
                  return;
                }
                submit();
              }}
              onPaste={onPaste}
              pasteBehavior="report"
              pasteMaxSize={MAX_ATTACHMENT_BYTES}
              placeholder={props.placeholder}
              accessibilityLabel={props.placeholder}
              testID={prefix() + "composer-input"}
              multiline
              submitBehavior="submit"
              class="bg-transparent text-[13.5px] placeholder:text-faint"
              style={{
                minHeight: 36,
                maxHeight: 150,
                paddingVertical: 2,
                paddingHorizontal: 0,
                lineHeight: 21.5,
                color: composing() ? token("foreground") : "transparent",
                caretColor: token("foreground"),
                selectionColor: token("accent-weak"),
              }}
            />
          </View>
        </View>

        <View class="flex-row items-center gap-1.5 border-t border-border bg-surface-2 px-2.5 py-1.5">
          <View class="flex-1 flex-row items-center gap-1 min-w-0" style={{ overflow: "hidden" }}>
            <ChoicePopover
              open={footerMenu() === "attach"}
              onOpenChange={(open) => {
                if (attachDisabled() && open) return;
                footerMenu.set(open ? "attach" : null);
              }}
              placement="top"
              align="start"
              width={224}
              listMaxHeight={180}
              trigger={
                <View
                  class={"flex-row items-center gap-1 rounded-lg border border-border px-2 h-7 hover:bg-surface " + COLOR_MOTION_CLASS + " " + (attachDisabled() ? "opacity-50" : "bg-surface")}
                  role="button"
                  accessibilityLabel={t("action.addFiles")}
                  testID={prefix() + "attach-menu"}
                  style={{ flexShrink: 0 }}
                >
                  <View class="text-muted-foreground"><Icon name="paperclip" size={14} /></View>
                  <View class="text-faint"><Icon name="chevron-down" size={11} /></View>
                </View>
              }
            >
              <OptionRow
                icon="paperclip"
                showCheck={false}
                disabled={attachDisabled()}
                title={t("action.addFiles")}
                testID={prefix() + "attach-file"}
                onPress={() => {
                  footerMenu.set(null);
                  void props.attachments.pickFiles();
                }}
              />
              <OptionRow
                icon="image"
                showCheck={false}
                disabled={attachDisabled()}
                title={t("action.addImages")}
                testID={prefix() + "attach-image"}
                onPress={() => {
                  footerMenu.set(null);
                  void props.attachments.pickImages();
                }}
              />
              <OptionRow
                icon="clipboard"
                showCheck={false}
                disabled={attachDisabled()}
                title={t("composer.pasteImageOrText")}
                testID={prefix() + "attach-clipboard"}
                onPress={() => {
                  footerMenu.set(null);
                  void props.attachments.pasteClipboard(insertPastedText);
                }}
              />
            </ChoicePopover>

            <If when={!(props.projectFixed && props.projectFixed())}>
              <ProjectPopover
                state={s}
                open={projectOpen}
                setOpen={projectOpen.set}
                disabled={selectorsDisabled()}
              />
            </If>
            <If when={!!(props.projectFixed && props.projectFixed())}>
              <View
                class={"flex-row items-center gap-1.5 rounded-lg px-2 h-7 " + (s.project() ? "text-muted-foreground" : "text-warning")}
                accessibilityLabel={t("chat.currentProject")}
                testID="composer-project-fixed"
                style={{ flexShrink: 0, minWidth: 0, overflow: "hidden" }}
              >
                <View class={"shrink-0 " + (s.project() ? "text-faint" : "text-warning")}>
                  <Icon name="folder" size={13} />
                </View>
                <Text class="text-xs text-foreground font-medium truncate" style={{ maxWidth: 120 }}>
                  {s.project() ? s.project()!.name : t("project.selectProject")}
                </Text>
              </View>
            </If>
            <If when={fixedAgent() !== null}>
              <View
                class="flex-row items-center gap-1.5 px-1 h-7"
                accessibilityLabel={t("agentLanes.roleFixedLabel")}
                testID="composer-agent-fixed"
              >
                <Chip label={fixedAgent() || ""} tone="accent" />
              </View>
            </If>
            <ModelPopover
              state={s}
              value={props.model}
              onChange={props.onModelChange}
              open={modelOpen}
              setOpen={modelOpen.set}
              disabled={selectorsDisabled()}
            />
          </View>

          <View class="flex-row items-center gap-1.5 shrink-0">
            <ApprovalPolicyPopover
              state={s}
              value={props.policy()}
              onChange={props.onPolicyChange}
              open={policyOpen}
              setOpen={policyOpen.set}
              disabled={selectorsDisabled()}
              testID={prefix() + "approval-policy"}
            />
            <ChoicePopover
              open={footerMenu() === "more"}
              onOpenChange={(open) => {
                if (selectorsDisabled() && open) return;
                footerMenu.set(open ? "more" : null);
              }}
              placement="top"
              align="end"
              width={320}
              listMaxHeight={320}
              footerNote={s.settings().showShortcutHints ? (props.busy() && props.onQueue ? t("chat.enterQueueHint") : t("chat.sendShortcutHint")) : undefined}
              trigger={
                <View
                  class={"flex-row items-center gap-1.5 h-7 rounded-lg px-2 " + (selectorsDisabled() ? "opacity-50" : "hover:bg-surface " + COLOR_MOTION_CLASS)}
                  role="button"
                  accessibilityLabel={t("chat.moreRunOptions")}
                  accessibilityState={{ disabled: selectorsDisabled() }}
                  testID="composer-more-options"
                  style={{ flexShrink: 0 }}
                >
                  <View class="text-muted-foreground"><Icon name="sliders-horizontal" size={13} /></View>
                  <Text class="text-xs text-muted-foreground">{thinkingLevelLabel(props.thinking())}</Text>
                  <View class="text-faint"><Icon name="chevron-down" size={11} /></View>
                </View>
              }
            >
              <View class="w-full flex-col gap-3 px-1.5 py-1">
                <View class="flex-col gap-2">
                  <Text class="text-xs text-muted-foreground font-medium px-1">{t("chat.reasoningEffortLabel")}</Text>
                  <View class="flex-row flex-wrap gap-1.5">
                    <Each of={THINKING_LEVELS} key={(o) => o.value}>
                      {(o) => (
                        <View
                          class={"rounded-lg border px-2.5 py-1 " + (selectorsDisabled() ? "opacity-50 " : "") + (props.thinking() === o().value ? "border-accent bg-accent-weak" : "border-border bg-surface hover:bg-surface-2")}
                          role="button"
                          accessibilityLabel={t(o().title)}
                          accessibilityState={{ disabled: selectorsDisabled(), selected: props.thinking() === o().value }}
                          testID={"thinking-option-" + o().value}
                          onPress={() => {
                            if (selectorsDisabled()) return;
                            props.onThinkingChange(o().value);
                            footerMenu.set(null);
                          }}
                        >
                          <Text class={"text-xs " + (props.thinking() === o().value ? "text-accent font-semibold" : "text-foreground")}>{thinkingLevelLabel(o().value)}</Text>
                        </View>
                      )}
                    </Each>
                  </View>
                </View>

                <If when={!!props.agent && fixedAgent() === null}>
                  <View class="flex-col gap-1.5 border-t border-border pt-2">
                    <Text class="text-xs text-muted-foreground font-medium px-1">{t("chat.sessionAgentPreset")}</Text>
                    <OptionRow
                      title={t("common.autoDefault")}
                      selected={agentValue() === "auto"}
                      disabled={selectorsDisabled()}
                      testID="agent-option-auto"
                      onPress={() => {
                        if (agentValue() !== "auto") changeAgent("auto");
                        footerMenu.set(null);
                      }}
                    />
                    <Each of={s.agents()} key={(agent) => agent.id}>
                      {(agent) => (
                        <OptionRow
                          title={agent().name}
                          description={agent().description || agent().alias}
                          truncateDescription
                          selected={agentValue() === agent().id || agentValue() === agent().alias}
                          disabled={selectorsDisabled()}
                          testID={"agent-option-" + agent().alias}
                          onPress={() => {
                            if (agentValue() !== agent().id) changeAgent(agent().id);
                            footerMenu.set(null);
                          }}
                        />
                      )}
                    </Each>
                  </View>
                </If>

              </View>
            </ChoicePopover>
            <If when={!!props.extraFooterActions}>
              {props.extraFooterActions ? props.extraFooterActions() : null}
            </If>
            <If when={props.busy() && canQueue()}>
              <Btn
                size="sm"
                onPress={() => submit()}
                accessibilityLabel={t("action.queueFollowUp")}
                testID={prefix() + "followup-button"}
              >
                <Icon name="send" size={12} />
                <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t("chat.followUp")}</Text>
              </Btn>
            </If>
            <If when={props.busy() && !props.canStop}>
              <Btn
                variant="primary"
                size="sm"
                disabled={true}
                testID={prefix() + "busy-button"}
              >
                <View class="animate-spin motion-reduce:animate-none">
                  <Icon name="loader-circle" size={12} />
                </View>
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>
                  {props.busyLabel ? props.busyLabel : t("status.workingLabel")}
                </Text>
              </Btn>
            </If>
            <If when={!props.busy() || !!props.canStop}>
              <Btn
                variant={props.busy() ? "danger" : "primary"}
                size="sm"
                disabled={!props.busy() && !canSend()}
                onPress={() => props.busy() ? props.onStop?.() : submit()}
                accessibilityLabel={props.busy() ? t("action.stop") : props.submitLabel ? props.submitLabel : t("action.send")}
                testID={prefix() + (props.busy() ? "stop-button" : "send-button")}
              >
                <AnimatedIcon name={props.busy() ? "square" : props.submitIcon || "send"} size={props.busy() ? 12 : 14} identity={props.busy()} />
                <If when={!props.busy() && !!props.submitLabel}>
                  <Text class="text-[12px] text-primary-foreground whitespace-nowrap" style={{ fontWeight: 600 }}>
                    {props.submitLabel || ""}
                  </Text>
                </If>
              </Btn>
            </If>
          </View>
        </View>
      </View>
    </View>
  );
}
