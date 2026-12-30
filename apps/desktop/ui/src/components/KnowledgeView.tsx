import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { signal, Text, View } from "nsh";
import { Input, Textarea } from "../ui/input";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { KnowledgeItem } from "../types";
import { Btn, FormSelect } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";
import {
  ExperienceCard,
  InstructionsCard,
  KnowledgeCard,
  ManifestCard,
  PlaybookCard,
} from "./knowledge/MemoryCards";

const KIND_ITEMS = [
  { value: "fact", title: "事实" },
  { value: "convention", title: "约定" },
  { value: "pitfall", title: "坑" },
  { value: "note", title: "笔记" },
];

const SCOPE_ITEMS = [
  { value: "project", title: "当前项目" },
  { value: "global", title: "全局（所有项目）" },
];

/** Memory Center settings section: repo rules (read-only), project knowledge, auto experiences. */
export function KnowledgeView(props: { state: AppState }) {
  const s = props.state;
  const editingId = signal<string | null>(null);
  const title = signal("");
  const content = signal("");
  const kind = signal("fact");
  const scope = signal<"project" | "global">("project");

  const effectiveScope = () => (s.project() === null ? "global" : scope());
  const resetForm = () => {
    editingId.set(null);
    kind.set("fact");
    title.set("");
    content.set("");
    scope.set(s.project() !== null ? "project" : "global");
  };
  const beginEdit = (item: KnowledgeItem) => {
    editingId.set(item.id);
    kind.set(item.kind);
    title.set(item.title);
    content.set(item.content);
    scope.set(item.projectId ? "project" : "global");
  };
  const submit = async () => {
    const ok = editingId()
      ? await s.updateKnowledge(editingId()!, kind(), title(), content(), effectiveScope())
      : await s.addKnowledge(kind(), title(), content(), effectiveScope());
    if (ok) resetForm();
  };
  const activeExperiences = () =>
    s.experiences().filter(
      (item) => item.injected ?? (item.status === "active" || item.status === "promoted"),
    ).length;

  return (
    <SettingsPage
      title="项目记忆"
      description={`${s.knowledgeItems().length} 条项目知识 · ${activeExperiences()} 条启用经验 · ${s.knowledgeInstructions().length} 份仓库规则`}
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <PlaybookCard state={s} />
        <ManifestCard state={s} />
        <InstructionsCard state={s} />

        <SwitchView identity={editingId() || "new"} preset={DETAIL_IN} testID="knowledge-editor-motion" class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="flex-row items-center gap-2">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
              {editingId() ? `编辑知识 · ${editingId()!.slice(0, 8)}` : "添加一条知识"}
            </Text>
            <View style={{ flex: 1 }} />
            <If when={editingId() !== null}>
              <Btn variant="pill" onPress={resetForm} testID="knowledge-cancel-edit">
                <Text class="text-[11.5px]">取消编辑</Text>
              </Btn>
            </If>
          </View>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            项目事实、约定与踩坑会作为「项目知识」注入后续对话、团队规划和团队 Worker 的上下文；停用后不再注入但保留记录。同一作用域内再次保存相同标题会覆盖原条目。
          </Text>
          <View class="flex-row gap-2">
            <View style={{ width: 110 }}>
              <FormSelect
                value={kind()}
                items={KIND_ITEMS}
                onChange={(v) => kind.set(v)}
                accessibilityLabel="知识类型"
                testID="knowledge-kind"
              />
            </View>
            <View style={{ width: 160 }}>
              <FormSelect
                value={effectiveScope()}
                items={SCOPE_ITEMS}
                onChange={(v) => scope.set(v === "global" ? "global" : "project")}
                accessibilityLabel="知识作用域"
                testID="knowledge-scope"
              />
            </View>
            <Input
              value={title()}
              onChange={(e) => title.set(e.value)}
              placeholder="标题，例如：接口字段使用 camelCase"
              accessibilityLabel="知识标题"
              testID="knowledge-title"
              style={{ height: 36, flex: 1 }}
            />
          </View>
          <Textarea
            value={content()}
            onChange={(e) => content.set(e.value)}
            placeholder="内容：写明事实、约束和适用范围…"
            accessibilityLabel="知识内容"
            testID="knowledge-content"
            style={{ minHeight: 64, maxHeight: 160, paddingVertical: 8 }}
          />
          <View class="flex-row items-center justify-end gap-2">
            <If when={s.project() === null}>
              <Text class="text-[11px] text-faint">未选择项目，将保存为全局知识</Text>
              <View style={{ flex: 1 }} />
            </If>
            <Btn variant="primary" disabled={s.knowledgeBusy()} onPress={() => void submit()} testID="knowledge-add">
              <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.knowledgeBusy() ? "保存中…" : editingId() ? "保存修改" : "添加知识"}
              </Text>
            </Btn>
          </View>
        </SwitchView>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            项目知识 (KNOWLEDGE)
          </Text>
          <If when={s.knowledgeItems().length === 0}>
            <EntryView preset={CARD_IN} class="flex-col items-center gap-2 pt-6 px-4">
              <View class="text-faint"><Icon name="book-open" size={28} /></View>
              <Text class="text-[13px] text-muted-foreground">还没有知识条目。添加第一条项目事实、约定或踩坑吧。</Text>
            </EntryView>
          </If>
          <Each of={s.knowledgeItems()} key={(item) => item.id}>
            {(item, index) => <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><KnowledgeCard state={s} item={() => item()} onEdit={beginEdit} /></EntryView>}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            自动经验 (EXPERIENCES)
          </Text>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            由运行结束后的自动复盘与进化中心知识提案生成；启用中的经验会与项目知识一起注入上下文，失败反馈会自动降低置信度。
          </Text>
          <If when={s.experiences().length === 0}>
            <Text class="text-[12px] text-muted-foreground">还没有自动经验。完成几次运行后会自动出现。</Text>
          </If>
          <Each of={s.experiences()} key={(exp) => exp.id}>
            {(exp, index) => <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><ExperienceCard state={s} item={() => exp()} /></EntryView>}
          </Each>
        </View>
      </View>
    </SettingsPage>
  );
}
