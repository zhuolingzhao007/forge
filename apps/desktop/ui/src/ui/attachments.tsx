import { Image, Text, View } from "nsh";
import type { ViewStyle } from "nsh";
import { Icon } from "ui-native";
import type { AttachmentMeta, ChatAttachment } from "../types";
import { formatBytes } from "./format";
import { t } from "../i18n";

/** 已发送消息里的附件小卡片（只保留名称、类型与大小）。 */
export function AttachmentChip(props: { att: () => AttachmentMeta }) {
  const a = () => props.att();
  return (
    <View class="flex-row items-center gap-1.5 rounded-[7px] border border-border bg-surface-2 px-2 py-1" style={{ maxWidth: 250 }}>
      <View class="text-muted-foreground">
        <Icon name={a().kind === "image" ? "image" : "file"} size={13} />
      </View>
      <Text class="text-[11.5px] text-foreground truncate" style={{ fontWeight: 500, maxWidth: 160 }}>{a().name}</Text>
      <Text class="text-[10.5px] text-faint">{formatBytes(a().size)}</Text>
    </View>
  );
}

/** 输入框上方的待发送附件：图片显示缩略图，文件显示文件卡片，粘贴的大文本显示文本预览，都可移除。 */
export function PendingAttachmentTile(props: { att: () => ChatAttachment; onRemove: () => void }) {
  const a = () => props.att();
  const isText = () => a().previewText !== undefined;
  const isImage = () => !isText() && a().kind === "image" && !!a().previewUrl;
  const previewLines = () => (a().previewText || "").split("\n");
  const rootClass = () => {
    if (isText()) return "flex-col rounded-[10px] border border-border bg-surface-2 overflow-hidden";
    return "flex-row items-center gap-2 rounded-[9px] border border-border bg-surface-2";
  };
  const rootStyle = (): ViewStyle => {
    if (isText()) return { width: "100%" };
    if (isImage()) return { width: 96, height: 68, padding: 0, overflow: "hidden" };
    return { paddingLeft: 7, paddingRight: 7, paddingTop: 5, paddingBottom: 5, maxWidth: 230 };
  };
  return (
    <View class={rootClass()} style={rootStyle()}>
      <If when={isText()}>
        <View class="flex-row items-center gap-1.5 border-b border-border px-2.5 py-1.5">
          <View class="text-muted-foreground">
            <Icon name="file" size={12} />
          </View>
          <Text class="text-[11.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>{a().name}</Text>
          <Text class="text-[10.5px] text-faint">
            {t("common.charCount", { n: a().textChars ?? (a().previewText || "").length })}{a().textLines ? ` · ${t("common.linesCount", { n: a().textLines })}` : ""}
          </Text>
          <View
            class="items-center justify-center rounded-[5px] text-muted-foreground"
            style={{ width: 18, height: 18 }}
            role="button"
            accessibilityLabel={t("action.removeItem", { name: a().name })}
            onPress={() => props.onRemove()}
          >
            <Icon name="x" size={11} />
          </View>
        </View>
        <View class="flex-col gap-[1px] px-2.5 py-2">
          <Each of={previewLines()} key="index">
            {(line) => (
              <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
                {line()}
              </Text>
            )}
          </Each>
        </View>
      </If>
      <If when={isImage()}>
        <Image
          src={a().previewUrl || ""}
          accessibilityLabel={a().name}
          style={{ width: 96, height: 68, objectFit: "cover" }}
        />
        <View
          class="absolute items-center justify-center rounded-full"
          style={{ top: 4, right: 4, width: 18, height: 18, backgroundColor: "rgba(16,24,40,0.62)" }}
          role="button"
          accessibilityLabel={t("action.removeItem", { name: a().name })}
          onPress={() => props.onRemove()}
        >
          <View class="text-primary-foreground">
            <Icon name="x" size={10} />
          </View>
        </View>
      </If>
      <If when={!isText() && !isImage()}>
        <View class="items-center justify-center rounded-[7px] border border-border bg-surface text-muted-foreground" style={{ width: 30, height: 30, flexShrink: 0 }}>
          <Icon name="file" size={15} />
        </View>
        <View class="flex-col" style={{ minWidth: 0 }}>
          <Text class="text-[12px] text-foreground truncate" style={{ fontWeight: 550, maxWidth: 138 }}>{a().name}</Text>
          <Text class="text-[10.5px] text-faint">{formatBytes(a().size)} · {t("common.file")}</Text>
        </View>
        <View
          class="items-center justify-center rounded-[6px] border border-border bg-surface text-muted-foreground"
          style={{ width: 20, height: 20, flexShrink: 0 }}
          role="button"
          accessibilityLabel={t("action.removeItem", { name: a().name })}
          onPress={() => props.onRemove()}
        >
          <Icon name="x" size={11} />
        </View>
      </If>
    </View>
  );
}
