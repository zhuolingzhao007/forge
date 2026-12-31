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
import { t, msgKey } from "../i18n";

const KIND_ITEMS = [
  { value: "fact", title: msgKey("knowledge.factLabel") },
  { value: "convention", title: msgKey("knowledge.conventionLabel") },
  { value: "pitfall", title: msgKey("knowledge.pitfallLabel") },
  { value: "note", title: msgKey("common.note") },
];

const SCOPE_ITEMS = [
  { value: "project", title: msgKey("project.currentProject") },
  { value: "global", title: msgKey("common.globalAllProjects") },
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
      title={t("knowledge.projectMemory")}
      description={t("knowledge.memorySummaryCounts", { knowledge: s.knowledgeItems().length, exp: activeExperiences(), rules: s.knowledgeInstructions().length })}
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <PlaybookCard state={s} />
        <ManifestCard state={s} />
        <InstructionsCard state={s} />

        <SwitchView identity={editingId() || "new"} preset={DETAIL_IN} testID="knowledge-editor-motion" class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="flex-row items-center gap-2">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
              {editingId() ? t("knowledge.editTitle", { id: editingId()!.slice(0, 8) }) : t("knowledge.addEntryTitle")}
            </Text>
            <View style={{ flex: 1 }} />
            <If when={editingId() !== null}>
              <Btn variant="pill" onPress={resetForm} testID="knowledge-cancel-edit">
                <Text class="text-[11.5px]">{t("action.cancelEdit")}</Text>
              </Btn>
            </If>
          </View>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {t("knowledge.injectScopeDesc")}
          </Text>
          <View class="flex-row gap-2">
            <View style={{ width: 110 }}>
              <FormSelect
                value={kind()}
                items={KIND_ITEMS.map((it) => ({ ...it, title: t(it.title) }))}
                onChange={(v) => kind.set(v)}
                accessibilityLabel={t("knowledge.typeLabel")}
                testID="knowledge-kind"
              />
            </View>
            <View style={{ width: 160 }}>
              <FormSelect
                value={effectiveScope()}
                items={SCOPE_ITEMS.map((it) => ({ ...it, title: t(it.title) }))}
                onChange={(v) => scope.set(v === "global" ? "global" : "project")}
                accessibilityLabel={t("knowledge.knowledgeScope")}
                testID="knowledge-scope"
              />
            </View>
            <Input
              value={title()}
              onChange={(e) => title.set(e.value)}
              placeholder={t("knowledge.titlePlaceholder")}
              accessibilityLabel={t("knowledge.titleLabel")}
              testID="knowledge-title"
              style={{ height: 36, flex: 1 }}
            />
          </View>
          <Textarea
            value={content()}
            onChange={(e) => content.set(e.value)}
            placeholder={t("knowledge.contentPlaceholder")}
            accessibilityLabel={t("knowledge.contentLabel")}
            testID="knowledge-content"
            style={{ minHeight: 64, maxHeight: 160, paddingVertical: 8 }}
          />
          <View class="flex-row items-center justify-end gap-2">
            <If when={s.project() === null}>
              <Text class="text-[11px] text-faint">{t("knowledge.globalKnowledgeNote")}</Text>
              <View style={{ flex: 1 }} />
            </If>
            <Btn variant="primary" disabled={s.knowledgeBusy()} onPress={() => void submit()} testID="knowledge-add">
              <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.knowledgeBusy() ? t("status.savingLabel") : editingId() ? t("action.saveChanges") : t("knowledge.addKnowledge")}
              </Text>
            </Btn>
          </View>
        </SwitchView>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            {t("knowledge.projectKnowledgeTitle")}
          </Text>
          <If when={s.knowledgeItems().length === 0}>
            <EntryView preset={CARD_IN} class="flex-col items-center gap-2 pt-6 px-4">
              <View class="text-faint"><Icon name="book-open" size={28} /></View>
              <Text class="text-[13px] text-muted-foreground">{t("knowledge.emptyHint")}</Text>
            </EntryView>
          </If>
          <Each of={s.knowledgeItems()} key={(item) => item.id}>
            {(item, index) => <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><KnowledgeCard state={s} item={() => item()} onEdit={beginEdit} /></EntryView>}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            {t("knowledge.autoExperiencesTitle")}
          </Text>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {t("evolution.experienceSourceDesc")}
          </Text>
          <If when={s.experiences().length === 0}>
            <Text class="text-[12px] text-muted-foreground">{t("knowledge.noAutoExperienceHint")}</Text>
          </If>
          <Each of={s.experiences()} key={(exp) => exp.id}>
            {(exp, index) => <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><ExperienceCard state={s} item={() => exp()} /></EntryView>}
          </Each>
        </View>
      </View>
    </SettingsPage>
  );
}
