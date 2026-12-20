import { effect, Scroll, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { kindLabel, relativeTime } from "../ui/format";
import { Btn, Chip, FormSelect } from "../ui/primitives";

export function KnowledgeView(props: { state: AppState }) {
  const s = props.state;
  const title = signal("");
  const content = signal("");
  const kind = signal("fact");

  effect(() => {
    if (s.nav() === "knowledge") {
      const pid = s.project() ? s.project()!.id : "";
      // reload when the page opens or the project changes
      pid;
      void s.loadKnowledge();
    }
  });

  const submit = async () => {
    const ok = await s.addKnowledge(kind(), title(), content());
    if (ok) {
      title.set("");
      content.set("");
    }
  };

  const inputClass = "rounded-[8px] border border-border-strong bg-surface px-2.5 text-[13px] text-foreground placeholder:text-faint focus:border-primary";

  return (
    <View class="flex-1 flex-col bg-background" style={{ minWidth: 0, minHeight: 0 }}>
      <View class="flex-row items-center gap-2 border-b border-border bg-surface px-4" style={{ height: 44, flexShrink: 0 }}>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>知识库</Text>
        <Text class="text-[11.5px] text-muted-foreground">{s.knowledgeItems().length} 条知识</Text>
      </View>
      <Scroll class="flex-1" style={{ minHeight: 0 }}>
        <View
          class="flex-col gap-3"
          style={{ width: "100%", maxWidth: 820, alignSelf: "center", paddingLeft: 16, paddingRight: 16, paddingTop: 20, paddingBottom: 24 }}
        >
          <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>添加一条知识</Text>
            <Text class="text-[11.5px] text-muted-foreground">
              项目事实、约定与踩坑会在后续运行中注入 Agent 的系统提示词。
            </Text>
            <View class="flex-row gap-2">
              <View style={{ width: 140 }}>
                <FormSelect
                  value={kind()}
                  items={[
                    { value: "fact", title: "事实" },
                    { value: "convention", title: "约定" },
                    { value: "pitfall", title: "坑" },
                    { value: "note", title: "笔记" },
                  ]}
                  onChange={(v) => kind.set(v)}
                  accessibilityLabel="知识类型"
                />
              </View>
              <Input
                value={title()}
                onChange={(e) => title.set(e.value)}
                placeholder="标题，例如：接口字段使用 camelCase"
                accessibilityLabel="知识标题"
                testID="knowledge-title"
                class={inputClass}
                style={{ height: 36, flex: 1 }}
              />
            </View>
            <Input
              value={content()}
              onChange={(e) => content.set(e.value)}
              placeholder="内容：写明事实、约束和适用范围…"
              accessibilityLabel="知识内容"
              testID="knowledge-content"
              multiline
              class={inputClass}
              style={{ minHeight: 64, maxHeight: 160, paddingVertical: 8 }}
            />
            <View class="flex-row items-center justify-end gap-2">
              <Btn variant="primary" disabled={s.knowledgeBusy()} onPress={() => void submit()} testID="knowledge-add">
                <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                  {s.knowledgeBusy() ? "保存中…" : "添加知识"}
                </Text>
              </Btn>
            </View>
          </View>

          <If when={s.knowledgeItems().length === 0}>
            <View class="flex-col items-center gap-2 pt-8 px-4">
              <View class="text-faint">
                <Icon name="book-open" size={28} />
              </View>
              <Text class="text-[13px] text-muted-foreground">还没有知识条目，添加第一条项目事实吧。</Text>
            </View>
          </If>
          <Each of={s.knowledgeItems()} key={(k) => k.id}>
            {(item) => (
              <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
                <View class="flex-row items-center gap-2">
                  <Chip label={kindLabel(item().kind)} tone="accent" />
                  <Text class="flex-1 text-[13px] text-foreground" style={{ fontWeight: 550 }}>{item().title}</Text>
                  <Text class="text-[11px] text-faint">{relativeTime(item().updatedAt)}</Text>
                </View>
                <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>{item().content}</Text>
              </View>
            )}
          </Each>

          <If when={s.experiences().length > 0}>
            <Text class="text-faint uppercase tracking-[0.05em] pt-2" style={{ fontSize: 11, fontWeight: 650 }}>经验 (Experiences)</Text>
          </If>
          <Each of={s.experiences()} key={(e) => e.id}>
            {(exp) => (
              <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3.5 py-3">
                <View class="flex-row items-center gap-2">
                  <Chip label={exp().status} />
                  <Text class="flex-1 text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{exp().title}</Text>
                  <Text class="text-[11px] text-faint">×{exp().occurrences}</Text>
                </View>
                <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>{exp().rule}</Text>
              </View>
            )}
          </Each>
        </View>
      </Scroll>
    </View>
  );
}
