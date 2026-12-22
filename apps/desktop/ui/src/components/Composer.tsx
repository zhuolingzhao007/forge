import { signal, Text, token, View } from "nsh";
import type { InputRef, PasteEvent, Signal } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { MAX_ATTACHMENT_BYTES } from "../state/attachments";
import type { ChatAttachment } from "../types";
import { PendingAttachmentTile } from "../ui/attachments";
import { Btn, IconBtn } from "../ui/primitives";
import { ApprovalPolicyPopover } from "./ApprovalPolicyPopover";
import { AgentPopover } from "./AgentPopover";
import { ModelPopover } from "./ModelPopover";
import { ProjectPopover } from "./ProjectPopover";
import { ThinkingPopover } from "./ThinkingPopover";

export type ComposerAttachmentSource = {
  list: () => ChatAttachment[];
  remove: (id: string) => void;
  pickFiles: () => Promise<void>;
  pickImages: () => Promise<void>;
  pasteClipboard: (insertText: (text: string) => void) => Promise<void>;
  handlePaste: (event: PasteEvent, insertText: (text: string) => void) => void;
};

/** Shared composer used by chat and team: attachments, per-conversation context footer, send/stop state. */
export function Composer(props: {
  s: AppState;
  draft: Signal<string>;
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
}) {
  const s = props.s;
  const prefix = () => props.idPrefix || "";
  const projectOpen = signal(false);
  const agentOpen = signal(false);
  const modelOpen = signal(false);
  const thinkingOpen = signal(false);
  const policyOpen = signal(false);

  const insertPastedText = (text: string) => {
    const ref = props.inputRef();
    if (ref) ref.insertText(text);
    else props.draft.update((v) => v + text);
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

  return (
    <View class="items-center" style={{ flexShrink: 0, paddingLeft: 16, paddingRight: 16, paddingTop: 8, paddingBottom: 14 }}>
      <View
        class="flex-col rounded-[16px] border border-border-strong bg-surface overflow-hidden transition duration-150 focus-within:border-primary"
        style={{
          width: "100%",
          maxWidth: 840,
          boxShadow: "0 10px 30px rgba(16,24,40,0.08), 0 1px 3px rgba(16,24,40,0.05)",
        }}
      >
        <If when={props.attachments.list().length > 0}>
          <View class="flex-row flex-wrap gap-2 px-3.5 pt-3">
            <Each of={props.attachments.list()} key={(a) => a.id}>
              {(att) => <PendingAttachmentTile att={() => att()} onRemove={() => props.attachments.remove(att().id)} />}
            </Each>
          </View>
        </If>

        <View class="px-[15px] pt-[11px] pb-1">
          <Input
            ref={props.inputRef}
            value={props.draft()}
            onChange={(e) => props.draft.set(e.value)}
            onSubmit={() => {
              if (!props.busy()) props.onSend();
              else if (props.onQueue) props.onQueue();
            }}
            onPaste={onPaste}
            pasteBehavior="report"
            pasteMaxSize={MAX_ATTACHMENT_BYTES}
            placeholder={props.placeholder}
            accessibilityLabel={props.placeholder}
            testID={prefix() + "composer-input"}
            multiline
            submitBehavior="submit"
            class="bg-transparent text-[13.5px] text-foreground placeholder:text-faint"
            style={{ minHeight: 46, maxHeight: 150, paddingVertical: 2, paddingHorizontal: 0, lineHeight: 21.5 }}
          />
        </View>

        <View class="flex-row items-center gap-1.5 border-t border-border bg-surface-2 px-2.5 pt-[7px] pb-2">
          <View class="flex-1 flex-row items-center gap-1" style={{ minWidth: 0 }}>
            <View
              class="flex-row items-center gap-[1px] rounded-[10px] border border-border bg-surface-2 p-[2px]"
              style={{ flexShrink: 0 }}
            >
              <IconBtn
                variant="icon-sm"
                name="paperclip"
                label="添加文件"
                size={14}
                disabled={attachDisabled()}
                onPress={() => void props.attachments.pickFiles()}
                testID={prefix() + "attach-file"}
              />
              <IconBtn
                variant="icon-sm"
                name="image"
                label="添加图片"
                size={14}
                disabled={attachDisabled()}
                onPress={() => void props.attachments.pickImages()}
                testID={prefix() + "attach-image"}
              />
              <IconBtn
                variant="icon-sm"
                name="clipboard"
                label="粘贴图片或大文本"
                size={14}
                disabled={attachDisabled()}
                onPress={() => void props.attachments.pasteClipboard(insertPastedText)}
                testID={prefix() + "attach-clipboard"}
              />
            </View>

            <View class="flex-1 flex-row flex-wrap items-center gap-[1px]" style={{ minWidth: 0 }}>
              <ProjectPopover
                state={s}
                open={projectOpen}
                setOpen={projectOpen.set}
                disabled={selectorsDisabled()}
              />
              <ModelPopover
                state={s}
                value={props.model}
                onChange={props.onModelChange}
                open={modelOpen}
                setOpen={modelOpen.set}
                disabled={selectorsDisabled()}
              />
              <If when={!!props.agent}>
                <AgentPopover
                  state={s}
                  value={props.agent || (() => "auto")}
                  onChange={props.onAgentChange || (() => {})}
                  open={agentOpen}
                  setOpen={agentOpen.set}
                  disabled={selectorsDisabled()}
                />
              </If>
              <ThinkingPopover
                value={props.thinking}
                onChange={props.onThinkingChange}
                open={thinkingOpen}
                setOpen={thinkingOpen.set}
                disabled={selectorsDisabled()}
              />
              <ApprovalPolicyPopover
                value={props.policy()}
                onChange={props.onPolicyChange}
                open={policyOpen}
                setOpen={policyOpen.set}
                disabled={selectorsDisabled()}
                testID={prefix() + "approval-policy"}
              />
            </View>
          </View>

          <View class="flex-row items-center gap-2" style={{ flexShrink: 0 }}>
            <If when={s.settings().showShortcutHints}>
              <Text class="text-[11px] text-faint whitespace-nowrap">
                {props.busy() && props.onQueue ? "Enter 追问排队 · Shift+Enter 换行" : "Enter 发送 · Shift+Enter 换行"}
              </Text>
            </If>
            <If when={props.busy()}>
              <If when={canQueue()}>
                <Btn
                  onPress={() => props.onQueue && props.onQueue()}
                  accessibilityLabel="追加追问"
                  testID={prefix() + "followup-button"}
                  style={{ height: 34, borderRadius: 10, paddingLeft: 10, paddingRight: 11 }}
                >
                  <Icon name="send" size={12} />
                  <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>追问</Text>
                </Btn>
              </If>
              <If
                when={!!props.canStop}
                else={
                  <Btn
                    variant="primary"
                    disabled={true}
                    testID={prefix() + "busy-button"}
                    style={{ height: 34, borderRadius: 10, paddingLeft: 11, paddingRight: 11 }}
                  >
                    <View class="animate-spin">
                      <Icon name="loader-circle" size={12} />
                    </View>
                    <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 600 }}>
                      {props.busyLabel || "处理中…"}
                    </Text>
                  </Btn>
                }
              >
                <Btn
                  variant="stop"
                  onPress={props.onStop}
                  accessibilityLabel="停止"
                  testID={prefix() + "stop-button"}
                  style={{ height: 34, width: 34, borderRadius: 10 }}
                >
                  <Icon name="square" size={12} />
                </Btn>
              </If>
            </If>
            <If when={!props.busy()}>
              <Btn
                variant="send"
                disabled={!canSend()}
                onPress={props.onSend}
                accessibilityLabel={props.submitLabel || "发送"}
                testID={prefix() + "send-button"}
                style={{
                  height: 34,
                  minWidth: 34,
                  width: props.submitLabel ? "auto" : 34,
                  borderRadius: 10,
                  paddingLeft: props.submitLabel ? 11 : 0,
                  paddingRight: props.submitLabel ? 12 : 0,
                  backgroundImage: `linear-gradient(135deg, ${token("primary")}, ${token("brand-end")})`,
                  boxShadow: `0 2px 8px ${token("accent-weak")}`,
                }}
              >
                <Icon name={props.submitIcon || "send"} size={14} />
                <If when={!!props.submitLabel}>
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
