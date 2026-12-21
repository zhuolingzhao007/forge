import { Text, View } from "nsh";
import type { InputRef, Signal } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import { PendingAttachmentTile } from "../../ui/attachments";
import { approvalPolicyLabel } from "../../ui/format";
import { Btn, Chip, IconBtn } from "../../ui/primitives";

/** Pinned chat composer: pending attachments, auto-growing input and send/stop controls. */
export function ChatComposer(props: { s: AppState; inputRef: Signal<InputRef | undefined>; onSend: () => void }) {
  const s = props.s;
  return (
    <View class="items-center" style={{ flexShrink: 0, paddingLeft: 16, paddingRight: 16, paddingTop: 10, paddingBottom: 14 }}>
      <View
        class="flex-col gap-1.5 rounded-[12px] border border-border-strong bg-surface pl-3 pr-2 pt-2 pb-1.5 focus-within:border-primary"
        style={{ width: "100%", maxWidth: 820, boxShadow: "0 1px 2px rgba(16,24,40,0.04)" }}
      >
        <If when={s.attachments().length > 0}>
          <View class="flex-row flex-wrap gap-1.5 pt-0.5">
            <Each of={s.attachments()} key={(a) => a.id}>
              {(att) => <PendingAttachmentTile att={() => att()} onRemove={() => s.removeAttachment(att().id)} />}
            </Each>
          </View>
        </If>
        <Input
          ref={props.inputRef}
          value={s.draft()}
          onChange={(e) => s.draft.set(e.value)}
          onSubmit={() => {
            if (!s.busy()) props.onSend();
          }}
          placeholder="描述你要完成的任务… 例如：修复登录后状态丢失的问题"
          accessibilityLabel="任务描述"
          testID="composer-input"
          multiline
          submitBehavior="submit"
          class="bg-transparent text-[13.5px] text-foreground placeholder:text-faint"
          style={{ minHeight: 22, maxHeight: 160, paddingVertical: 2, paddingHorizontal: 0, lineHeight: 21 }}
        />
        <View class="flex-row items-center gap-1.5">
          <IconBtn name="paperclip" label="添加文件" size={15} onPress={() => void s.pickFiles()} testID="attach-file" />
          <IconBtn name="image" label="添加图片" size={15} onPress={() => void s.pickImages()} testID="attach-image" />
          <IconBtn name="clipboard" label="粘贴图片" size={15} onPress={() => void s.pasteImage()} testID="attach-clipboard" />
          <View class="bg-border" style={{ width: 1, height: 18, marginLeft: 2, marginRight: 2, flexShrink: 0 }} />
          <Chip label={approvalPolicyLabel(s.settings().approvalPolicy)} />
          <If when={s.settings().contextMode}>
            <Chip label="Context Mode" tone="accent" />
          </If>
          <Chip label="Enter 发送 · Shift+Enter 换行" />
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
