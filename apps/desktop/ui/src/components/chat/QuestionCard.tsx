import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { PendingQuestion } from "../../types";
import { Btn, Chip } from "../../ui/primitives";

/** Structured clarification card for the `ask_user` tool (choice buttons + optional free text). */
export function QuestionCard(props: { question: () => PendingQuestion; onAnswer: (answer: string) => void }) {
  const q = () => props.question();
  const draft = signal("");
  const answer = (text: string) => {
    const trimmed = text.trim();
    if (!trimmed) return;
    draft.set("");
    props.onAnswer(trimmed);
  };
  return (
    <View class="flex-col my-2.5 rounded-[10px] border border-primary bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border bg-accent-weak px-3 py-[9px]">
        <View class="text-accent">
          <Icon name="message-square" size={14} />
        </View>
        <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>需要你的确认</Text>
        <Chip label="等待回答" tone="accent" />
      </View>
      <View class="flex-col gap-2 px-3 py-2.5">
        <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 19 }}>{q().question}</Text>
        <If when={(q().options || []).length > 0}>
          <View class="flex-row flex-wrap gap-1.5">
            <Each of={q().options || []} key="index">
              {(opt) => (
                <Btn variant="pill" onPress={() => answer(opt())} testID={"question-option-" + opt()}>
                  <Text class="text-[12px] text-foreground">{opt()}</Text>
                </Btn>
              )}
            </Each>
          </View>
        </If>
        <If when={q().allowFreeText}>
          <View class="flex-row items-center gap-2">
            <View class="flex-1 rounded-[8px] border border-border-strong bg-surface px-2.5">
              <Input
                value={draft()}
                onChange={(e) => draft.set(e.value)}
                onSubmit={() => answer(draft())}
                placeholder="输入你的回答…"
                accessibilityLabel="回答用户问题"
                class="text-[12.5px] text-foreground"
                style={{ height: 32 }}
              />
            </View>
            <Btn
              variant="primary"
              disabled={draft().trim() === ""}
              onPress={() => answer(draft())}
              testID="question-answer"
            >
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>回答</Text>
            </Btn>
          </View>
        </If>
      </View>
    </View>
  );
}
