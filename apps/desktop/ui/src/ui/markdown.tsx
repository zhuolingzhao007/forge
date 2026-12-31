import { openUrl, reduceMotion, View } from "nsh";
import { TextView } from "nsh/base";
import { t } from "../i18n";

/** Forge-token styling for NSH's native Markdown renderer (`TextView`). */
const MARKDOWN_CLASSES = {
  heading: "text-foreground",
  heading1: "text-[19px] mt-1",
  heading2: "text-[15.5px] mt-1",
  heading3: "text-[14px] mt-0.5",
  heading4: "text-[13px] mt-0.5",
  heading5: "text-[13px] mt-0.5",
  heading6: "text-[12.5px] mt-0.5",
  blockquote: "border-l-2 border-border-strong pl-3 text-muted-foreground",
  alert: "rounded-[8px] border border-border",
  code: "font-mono text-[11.5px] rounded-[4px] bg-surface-2 border border-border text-foreground",
  codeBlock: "rounded-[8px] border border-border bg-surface-2 overflow-hidden",
  codeBlockHeader: "px-2.5 py-1 border-b border-border bg-surface-2 text-faint text-[10.5px]",
  codeBlockCode: "p-2.5 text-[11.5px]",
  table: "rounded-[8px] border border-border",
  tableHead: "bg-surface-2",
  tableCell: "px-2.5 py-1.5 border-t border-border text-[12px]",
  tableHeaderCell: "text-muted-foreground",
  listMarker: "text-faint",
  taskMarkerChecked: "text-accent",
  link: "text-accent underline",
  rule: "border-border",
};

/**
 * NSH reads HTML inside Markdown by default (`html: true`). Model output is
 * untrusted, so keep raw HTML rendered as plain text unless a caller opts in.
 */
const MODEL_MARKDOWN_OPTIONS = { html: false } as const;

function StreamingCaret() {
  return (
    <View
      class="bg-primary"
      style={{
        width: 7,
        height: 15,
        borderRadius: 2,
        marginLeft: 3,
        animationName: reduceMotion() ? "none" : "pulse",
        animationDuration: "1s",
        animationIterationCount: "infinite",
      }}
    />
  );
}

/** Renders model text (Markdown) with NSH's TextView; streams incrementally when running. */
export function MarkdownText(props: { text: () => string; streaming?: () => boolean; class?: string }) {
  const streaming = () => (props.streaming ? props.streaming() : false);
  return (
    <TextView
      markdown={props.text()}
      options={{ streaming: streaming(), ...MODEL_MARKDOWN_OPTIONS }}
      streamingCaret={streaming() ? <StreamingCaret /> : undefined}
      selectable={true}
      class={"gap-2.5 text-[13px] text-foreground " + (props.class || "")}
      classes={MARKDOWN_CLASSES}
      styles={{ root: { lineHeight: 21.5 } }}
      codeBlockActions={[{ id: "copy", label: t("action.copyCode") }]}
      onLinkPress={(event) => {
        if (/^https?:\/\//i.test(event.url)) void openUrl(event.url).catch(() => {});
      }}
    />
  );
}
