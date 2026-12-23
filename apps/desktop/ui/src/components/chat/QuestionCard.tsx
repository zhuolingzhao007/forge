import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { PendingQuestion } from "../../types";
import { Btn, Chip } from "../../ui/primitives";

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
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>AI 在等你回答</Text>
        <Chip label="等待回答" tone="accent" />
        <View style={{ flex: 1 }} />
        <Text class="text-[10.5px] text-muted-foreground">点击选项或自定义输入</Text>
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[13px] text-foreground" style={{ lineHeight: 20 }}>{q().question}</Text>
        <If when={options().length > 0}>
          <View class="flex-col rounded-[9px] border border-border overflow-hidden">
            <Each of={options()} key="index">
              {(opt, index) => (
                <View
                  class={
                    "flex-row items-center gap-2 px-2.5 py-[9px] transition duration-150 hover:bg-surface-2 active:bg-accent-weak" +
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
          <View class="flex-1 rounded-[8px] border border-border-strong bg-surface px-2.5">
            <Input
              value={draft()}
              onChange={(e) => draft.set(e.value)}
              onSubmit={() => answer(draft())}
              placeholder="或者输入自定义回答…"
              accessibilityLabel="自定义回答"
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
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>发送</Text>
          </Btn>
        </View>
      </View>
    </View>
  );
}
