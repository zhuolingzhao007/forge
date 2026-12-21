import { signal, Text, View } from "nsh";
import type { InputRef, PasteEvent, Signal } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { MAX_ATTACHMENT_BYTES } from "../../state/attachments";
import { PendingAttachmentTile } from "../../ui/attachments";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { ApprovalPolicyPopover } from "../ApprovalPolicyPopover";
import { ModelPopover } from "../ModelPopover";
import { ProjectPopover } from "../ProjectPopover";
import { ThinkingPopover } from "../ThinkingPopover";

/** Pinned chat composer: project/model/thinking/policy for this conversation, paste previews and send/stop. */
export function ChatComposer(props: { s: AppState; inputRef: Signal<InputRef | undefined>; onSend: () => void }) {
  const s = props.s;
  const projectOpen = signal(false);
  const modelOpen = signal(false);
  const thinkingOpen = signal(false);
  const policyOpen = signal(false);

  const insertPastedText = (text: string) => {
    const ref = props.inputRef();
    if (ref) ref.insertText(text);
    else s.draft.update((v) => v + text);
  };

  const onPaste = (e: PasteEvent) => {
    s.handlePaste(e, insertPastedText);
  };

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
        <If when={s.attachments().length > 0}>
          <View class="flex-row flex-wrap gap-1.5 px-3.5 pt-3">
            <Each of={s.attachments()} key={(a) => a.id}>
              {(att) => <PendingAttachmentTile att={() => att()} onRemove={() => s.removeAttachment(att().id)} />}
            </Each>
          </View>
        </If>
        <View class="px-4 pt-3 pb-1">
          <Input
            ref={props.inputRef}
            value={s.draft()}
            onChange={(e) => s.draft.set(e.value)}
            onSubmit={() => {
              if (!s.busy()) props.onSend();
            }}
            onPaste={onPaste}
            pasteBehavior="report"
            pasteMaxSize={MAX_ATTACHMENT_BYTES}
            placeholder="描述你要完成的任务… 例如：修复登录后状态丢失的问题"
            accessibilityLabel="任务描述"
            testID="composer-input"
            multiline
            submitBehavior="submit"
            class="bg-transparent text-[13.5px] text-foreground placeholder:text-faint"
            style={{ minHeight: 34, maxHeight: 180, paddingVertical: 2, paddingHorizontal: 0, lineHeight: 21.5 }}
          />
        </View>
        <View class="flex-row flex-wrap items-center gap-1.5 border-t border-border px-3 pt-2 pb-1.5">
          <ProjectPopover state={s} open={projectOpen} setOpen={projectOpen.set} />
          <ModelPopover state={s} open={modelOpen} setOpen={modelOpen.set} disabled={s.anyBusy()} />
          <ThinkingPopover state={s} open={thinkingOpen} setOpen={thinkingOpen.set} disabled={s.anyBusy()} />
          <ApprovalPolicyPopover
            value={s.approvalPolicy()}
            onChange={(v) => void s.setApprovalPolicy(v)}
            open={policyOpen}
            setOpen={policyOpen.set}
            disabled={s.anyBusy()}
            testID="composer-approval-policy"
          />
        </View>
        <View class="flex-row items-center gap-1 px-3 pb-2 pt-0.5">
          <IconBtn name="paperclip" label="添加文件" size={15} onPress={() => void s.pickFiles()} testID="attach-file" />
          <IconBtn name="image" label="添加图片" size={15} onPress={() => void s.pickImages()} testID="attach-image" />
          <IconBtn
            name="clipboard"
            label="粘贴图片或大文本"
            size={15}
            onPress={() => void s.pasteClipboard(insertPastedText)}
            testID="attach-clipboard"
          />
          <If when={s.settings().showShortcutHints}>
            <View class="pl-1.5">
              <Chip label="Enter 发送 · Shift+Enter 换行" />
            </View>
          </If>
          <View class="flex-1" />
          <If
            when={s.busy()}
            else={
              <Btn
                variant="send"
                disabled={s.draft().trim() === "" && s.attachments().length === 0}
                onPress={props.onSend}
                accessibilityLabel="发送"
                testID="send-button"
              >
                <Icon name="send" size={15} />
              </Btn>
            }
          >
            <Btn variant="stop" onPress={() => void s.cancel()} accessibilityLabel="停止" testID="stop-button">
              <Icon name="square" size={12} />
            </Btn>
          </If>
        </View>
      </View>
    </View>
  );
}
