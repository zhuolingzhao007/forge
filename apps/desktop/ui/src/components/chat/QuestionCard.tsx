import { signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import { Icon } from "ui-native";
import type { PendingQuestion } from "../../types";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";
import { COLOR_MOTION_CLASS } from "../../ui/motion";

/** Clarification card for the `ask_user` tool: list-style options plus an always-available custom answer. */
export function QuestionCard(props: { question: () => PendingQuestion; onAnswer: (answer: string) => void }) {
  const q = () => props.question();
  const draft = signal("");
  const options = () => q().options || [];
  const answer = (text: string) => {
    const trimmed = text.trim();
    if (!trimmed) return;
    draft.set("");
    props.onAnswer(trimmed);
  };
  return (
    <View class="flex-col my-2.5 rounded-[12px] border border-primary bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border bg-accent-weak px-3 py-[9px]">
        <View class="text-accent">
          <Icon name="message-square" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{t("chat.aiWaitingReply")}</Text>
        <Chip label={t("status.waitingForAnswer")} tone="accent" />
        <View style={{ flex: 1 }} />
        <Text class="text-[10.5px] text-muted-foreground">{t("chat.pickOptionHint")}</Text>
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[13px] text-foreground" style={{ lineHeight: 20 }}>{q().question}</Text>
        <If when={options().length > 0}>
          <View class="flex-col rounded-[9px] border border-border overflow-hidden">
            <Each of={options()} key="index">
              {(opt, index) => (
                <View
                  class={
                    `flex-row items-center gap-2 px-2.5 py-[9px] ${COLOR_MOTION_CLASS} hover:bg-surface-2 active:bg-accent-weak` +
                    (index() < options().length - 1 ? " border-b border-border" : "")
                  }
                  role="button"
                  accessibilityLabel={opt()}
                  testID={"question-option-" + opt()}
                  onPress={() => answer(opt())}
                >
                  <View
                    class="items-center justify-center rounded-full border border-border-strong bg-surface-2"
                    style={{ width: 18, height: 18, flexShrink: 0 }}
                  >
                    <Text class="text-[10px] text-muted-foreground" style={{ fontWeight: 600 }}>
                      {String.fromCharCode(65 + (index() % 26))}
                    </Text>
                  </View>
                  <Text class="text-[12.5px] text-foreground flex-1" style={{ lineHeight: 18 }}>{opt()}</Text>
                  <View class="text-faint">
                    <Icon name="chevron-right" size={13} />
                  </View>
                </View>
              )}
            </Each>
          </View>
        </If>
        <View class="flex-row items-center gap-2">
          <View class="flex-1">
            <Input
              value={draft()}
              onChange={(e) => draft.set(e.value)}
              onSubmit={() => answer(draft())}
              placeholder={t("chat.customAnswerPlaceholderType")}
              accessibilityLabel={t("chat.customAnswerLabel")}
              testID="question-input"
              class="text-[12.5px] text-foreground"
              style={{ height: 34 }}
            />
          </View>
          <Btn
            variant="primary"
            disabled={draft().trim() === ""}
            onPress={() => answer(draft())}
            testID="question-answer"
          >
            <Icon name="send" size={11} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.send")}</Text>
          </Btn>
        </View>
      </View>
    </View>
  );
}
