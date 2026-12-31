import { EntryView, SwitchView } from "../ui/MotionView";
import { DETAIL_IN } from "../ui/motion";
import { Scroll, signal, Text, View } from "nsh";
import { Input, NativeInput } from "../ui/input";
import { Icon } from "ui-native";
import {
  SKILL_PHASE_OPTIONS,
  filterSkills,
  orderedPhases,
  parseToolNames,
  phaseLabel,
  validateSkillDraft,
  type SkillSourceFilter,
} from "../lib/skills";
import type { AppState } from "../store";
import type { SkillInfo } from "../types";
import { Btn, Chip, Field, FormSelect } from "../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, InlineNotice, SettingRow } from "./settings/parts";
import { t } from "../i18n";

function SkillDetailPane(props: {
  s: AppState;
  skill: () => SkillInfo;
  confirmDeleteId: () => string | null;
  deleteError: () => string;
  onSelectEdit: (skill: SkillInfo) => void;
  onSelectDuplicate: (skill: SkillInfo) => void;
  onUseInChat: (skill: SkillInfo) => void;
  onAskDelete: (id: string) => void;
  onCancelDelete: () => void;
  onConfirmDelete: (skill: SkillInfo) => void;
}) {
  const s = props.s;
  return (
    <View class="flex-col gap-3" testID={"skill-detail-" + props.skill().id}>
      <View class="flex-col gap-2">
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Text class="font-mono text-[14px] text-foreground" style={{ fontWeight: 650 }}>
            {props.skill().id}
          </Text>
          <Text class="text-[11px] text-faint">v{props.skill().version}</Text>
          <Chip
            label={props.skill().source === "overlay" ? t("settings.dataDirectory") : t("common.builtIn")}
            tone={props.skill().source === "overlay" ? "accent" : "default"}
          />
          <If when={props.skill().source === "overlay" && props.skill().builtin}>
            <Chip label={t("skills.overridesBuiltIn")} tone="warning" />
          </If>
          <Chip
            label={props.skill().manual ? t("skills.manualOnlyTrigger", { id: props.skill().id }) : t("common.auto")}
            tone={props.skill().manual ? "warning" : "default"}
          />
        </View>
        <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {props.skill().description || t("common.noDescriptionLabel")}
        </Text>
      </View>

      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Btn variant="pill" onPress={() => props.onSelectEdit(props.skill())} testID={"skill-edit-" + props.skill().id}>
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {props.skill().source === "overlay" ? t("action.editTitle") : t("action.customizeOverride")}
          </Text>
        </Btn>
        <Btn variant="pill" onPress={() => props.onSelectDuplicate(props.skill())} testID="skill-duplicate">
          <Text class="text-[11.5px] text-foreground">{t("action.duplicateAsSkill")}</Text>
        </Btn>
        <Btn
          variant="pill"
          onPress={() => props.onUseInChat(props.skill())}
          accessibilityLabel={t("skills.insertSlashCommand", { id: props.skill().id })}
          testID="skill-use-in-chat"
        >
          <Icon name="message-square" size={12} />
          <Text class="text-[11.5px] text-foreground">{t("action.useInChat")}</Text>
        </Btn>
        <If when={props.skill().source === "overlay"}>
          <View class="flex-1" />
          <If
            when={props.confirmDeleteId() === props.skill().id}
            else={
              <Btn
                variant="pill"
                onPress={() => props.onAskDelete(props.skill().id)}
                testID={"skill-delete-" + props.skill().id}
              >
                <Text class="text-[11.5px] text-danger">
                  {props.skill().builtin ? t("action.removeOverride") : t("action.delete")}
                </Text>
              </Btn>
            }
          >
            <InlineConfirm
              prompt={props.skill().builtin ? t("skills.removeOverrideConfirm", { id: props.skill().id }) : t("common.confirmDeleteNamed", { id: props.skill().id })}
              confirmLabel={props.skill().builtin ? t("action.restoreBuiltIn") : t("action.delete")}
              busy={s.skillsBusy()}
              onCancel={props.onCancelDelete}
              onConfirm={() => props.onConfirmDelete(props.skill())}
              testIDPrefix={"skill-delete-" + props.skill().id}
            />
          </If>
        </If>
      </View>
      <If when={props.deleteError() !== ""}>
        <InlineAlert tone="danger" text={props.deleteError()} />
      </If>

      <GroupSection
        title={t("skills.triggerScopeTitle")}
        footnote={
          props.skill().manual
            ? t("skills.invokeHint", { id: props.skill().id })
            : t("skills.autoTriggerDesc")
        }
      >
        <SettingRow
          label={t("mission.phasesLabel") + (props.skill().phases.length > 0 ? props.skill().phases.join(", ") : t("mission.allPhasesLabel"))}
          description={t("skills.phasesHint")}
        >
          <View class="flex-row items-center gap-1 flex-wrap">
            <If when={props.skill().phases.length > 0} else={<Chip label={t("common.all")} />}>
              <Each of={props.skill().phases} key={(p) => p}>
                {(p) => <Chip label={p() + " · " + phaseLabel(p())} />}
              </Each>
            </If>
          </View>
        </SettingRow>
        <SettingRow
          label={t("skills.requiredToolsShort") + (props.skill().requiresTools.length > 0 ? props.skill().requiresTools.join(", ") : t("common.none"))}
          description={t("skills.manifestToolsHint")}
          divided
        />
        <SettingRow
          label={t("chat.contextLimitLabel", { n: props.skill().maxContextTokens })}
          description={t("skills.manifestBudgetHint")}
          divided
        />
      </GroupSection>

      <GroupSection
        title={t("common.fullContent")}
        footnote={t("skills.overrideNoteDesc")}
      >
        <View class="px-3.5 py-3">
          <Text class="font-mono text-[12px] text-foreground" style={{ lineHeight: 18 }}>
            {props.skill().content}
          </Text>
        </View>
      </GroupSection>
    </View>
  );
}

/** Skills settings section: master-detail list on the left, detail or editor on the right. */
export function SkillsView(props: { state: AppState }) {
  const s = props.state;

  const query = signal("");
  const sourceFilter = signal<SkillSourceFilter>("all");
  const mode = signal<"detail" | "form">("detail");

  const editingId = signal<string | null>(null);
  const editingBuiltin = signal(false);
  const formId = signal("");
  const formDesc = signal("");
  const formPhases = signal<string[]>([]);
  const formManual = signal(false);
  const formMaxTokens = signal("1500");
  const formTools = signal("");
  const formContent = signal("");
  const formError = signal("");
  const formSubmitting = signal(false);

  const confirmDeleteId = signal<string | null>(null);
  const deleteError = signal("");

  const visibleSkills = () => filterSkills(s.skills(), query(), sourceFilter());
  const selectedSkill = () => s.skills().find((sk) => sk.id === s.skillsSelectedId()) || null;
  const loadingInitial = () => s.skillsBusy() && s.skills().length === 0 && mode() !== "form";
  const showForm = () => mode() === "form" || !selectedSkill();
  const busy = () => formSubmitting() || s.skillsBusy();

  const resetFormSignals = () => {
    editingId.set(null);
    editingBuiltin.set(false);
    formId.set("");
    formDesc.set("");
    formPhases.set([]);
    formManual.set(false);
    formMaxTokens.set("1500");
    formTools.set("");
    formContent.set("");
    formError.set("");
  };

  const selectRow = (id: string) => {
    s.selectSkill(id);
    mode.set("detail");
    formError.set("");
    deleteError.set("");
    confirmDeleteId.set(null);
  };

  const startNew = () => {
    resetFormSignals();
    confirmDeleteId.set(null);
    mode.set("form");
  };

  const startEdit = (skill: SkillInfo) => {
    editingId.set(skill.id);
    editingBuiltin.set(skill.source === "builtin");
    formId.set(skill.id);
    formDesc.set(skill.description);
    formPhases.set([...(skill.phases || [])]);
    formManual.set(skill.manual === true);
    formMaxTokens.set(String(skill.maxContextTokens || 1500));
    formTools.set((skill.requiresTools || []).join(", "));
    formContent.set(skill.content);
    formError.set("");
    confirmDeleteId.set(null);
    deleteError.set("");
    mode.set("form");
  };

  const startDuplicate = (skill: SkillInfo) => {
    editingId.set(null);
    editingBuiltin.set(false);
    formId.set((skill.id + "-copy").slice(0, 64));
    formDesc.set(skill.description);
    formPhases.set([...(skill.phases || [])]);
    formManual.set(skill.manual === true);
    formMaxTokens.set(String(skill.maxContextTokens || 1500));
    formTools.set((skill.requiresTools || []).join(", "));
    formContent.set(skill.content);
    formError.set("");
    confirmDeleteId.set(null);
    deleteError.set("");
    mode.set("form");
  };

  const togglePhase = (p: string) => {
    formPhases.update((list) => (list.includes(p) ? list.filter((x) => x !== p) : [...list, p]));
  };

  const phaseChoices = () => {
    const base = SKILL_PHASE_OPTIONS.map((o) => o.value);
    return [...base, ...formPhases().filter((p) => !base.includes(p))];
  };

  const maxTokenOptions = () => {
    const base = ["500", "600", "900", "1500", "2000", "3000", "5000"];
    const cur = formMaxTokens();
    if (!base.includes(cur)) base.unshift(cur);
    return base.map((v) => ({ value: v, title: `${v} tokens` + (v === "1500" ? t("common.defaultTag") : "") }));
  };

  const submitForm = async () => {
    if (formSubmitting()) return;
    const id = formId().trim();
    const err = validateSkillDraft({ id, content: formContent() });
    if (err) {
      formError.set(err);
      return;
    }
    if (editingId() === null && s.skills().some((sk) => sk.id === id)) {
      formError.set(t("error.skillExists", { id }));
      return;
    }
    formSubmitting.set(true);
    formError.set("");
    const res = await s.saveSkill({
      id,
      description: formDesc(),
      content: formContent(),
      phases: orderedPhases(formPhases()),
      requiresTools: parseToolNames(formTools()),
      maxContextTokens: Number(formMaxTokens()) || 1500,
      manual: formManual(),
    });
    formSubmitting.set(false);
    if (!res.ok) {
      formError.set(res.error || t("error.saveSkillFailed"));
      return;
    }
    mode.set("detail");
    confirmDeleteId.set(null);
    deleteError.set("");
  };

  const confirmDelete = async (skill: SkillInfo) => {
    const res = await s.deleteSkill(skill.id);
    if (res.ok) {
      confirmDeleteId.set(null);
      deleteError.set("");
      mode.set("detail");
    } else {
      deleteError.set(res.error || t("error.deleteSkillFailed"));
    }
  };

  const useInChat = (skill: SkillInfo) => {
    const cur = s.draft().trimStart();
    s.draft.set(`/${skill.id} ${cur}`);
    s.settingsOpen.set(false);
    s.selectNav("chat");
  };

  return (
    <View class="flex-1 flex-col bg-surface" style={{ minHeight: 0, minWidth: 0 }} testID="skills-master-detail">
      <View class="flex-row items-center gap-3 border-b border-border px-6 pt-4 pb-3" style={{ flexShrink: 0 }}>
        <View class="flex-1 flex-col gap-[2px]" style={{ minWidth: 0 }}>
          <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>{t("skills.title")}</Text>
          <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
            {t("skills.skillSourceSummary", { n: s.skills().length })}
          </Text>
        </View>
        <Btn variant="primary" onPress={startNew} testID="skill-new">
          <Icon name="plus" size={12} />
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("skills.newSkill")}</Text>
        </Btn>
      </View>

      <View class="flex-1 flex-row" style={{ minHeight: 0, minWidth: 0 }}>
        <View class="flex-col border-r border-border bg-surface-2" style={{ width: 224, flexShrink: 0 }}>
          <View class="flex-col gap-2 border-b border-border px-2.5 pt-2.5 pb-2" style={{ flexShrink: 0 }}>
            <Input
              value={query()}
              onChange={(e) => query.set(e.value)}
              placeholder={t("skills.searchPlaceholderId")}
              accessibilityLabel={t("skills.searchPlaceholderSkills")}
              testID="skill-search"
              class="text-[12px]"
              style={{ height: 30 }}
            />
            <View class="flex-row items-center gap-1">
              <Btn
                variant="pill"
                active={sourceFilter() === "all"}
                class="flex-1"
                style={{ height: 26 }}
                onPress={() => sourceFilter.set("all")}
                testID="skill-filter-all"
              >
                <Text class="text-[11px]">{t("common.all")}</Text>
              </Btn>
              <Btn
                variant="pill"
                active={sourceFilter() === "builtin"}
                class="flex-1"
                style={{ height: 26 }}
                onPress={() => sourceFilter.set("builtin")}
                testID="skill-filter-builtin"
              >
                <Text class="text-[11px]">{t("common.builtIn")}</Text>
              </Btn>
              <Btn
                variant="pill"
                active={sourceFilter() === "overlay"}
                class="flex-1"
                style={{ height: 26 }}
                onPress={() => sourceFilter.set("overlay")}
                testID="skill-filter-overlay"
              >
                <Text class="text-[11px]">{t("common.custom")}</Text>
              </Btn>
            </View>
            <If when={query().trim() !== "" || sourceFilter() !== "all"}>
              <Text class="text-[10.5px] text-faint px-0.5">
                {t("skills.showingCount", { visible: visibleSkills().length, total: s.skills().length })}
              </Text>
            </If>
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <SwitchView identity={sourceFilter() + ":" + visibleSkills().map((skill) => skill.id).join("|")} preset={DETAIL_IN} testID="skill-results-motion" class="flex-col gap-[2px] p-1.5">
              <If when={visibleSkills().length === 0}>
                <Text class="px-2 py-3 text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  {s.skills().length === 0
                    ? s.skillsBusy()
                      ? t("skills.loading")
                      : t("skills.emptySkills")
                    : t("skills.noFilterMatch")}
                </Text>
              </If>
              <Each of={visibleSkills()} key={(skill) => skill.id}>
                {(skill) => (
                  <Btn
                    variant="item"
                    active={editingId() !== null ? editingId() === skill().id : !showForm() && s.skillsSelectedId() === skill().id}
                    class="w-full items-start"
                    onPress={() => selectRow(skill().id)}
                    testID={"skill-select-" + skill().id}
                  >
                    <View class="flex-col gap-[3px] flex-1" style={{ minWidth: 0 }}>
                      <View class="flex-row items-center gap-1.5">
                        <Text
                          class="font-mono text-[12px] flex-1 truncate text-foreground"
                          style={{ fontWeight: 500 }}
                        >
                          {skill().id}
                        </Text>
                        <If when={skill().manual}>
                          <Chip label={t("common.manual")} tone="warning" />
                        </If>
                        <If when={skill().source === "overlay" && skill().builtin}>
                          <Chip label={t("common.override")} tone="accent" />
                        </If>
                      </View>
                      <Text class="text-[11px] text-muted-foreground truncate">
                        {(skill().source === "builtin" ? t("common.builtIn") : t("settings.dataDirectory")) +
                          " · " +
                          (skill().phases.length > 0 ? skill().phases.join(", ") : t("mission.allPhasesLabel"))}
                      </Text>
                    </View>
                  </Btn>
                )}
              </Each>
            </SwitchView>
          </Scroll>
        </View>

        <SwitchView identity={loadingInitial() ? "loading" : showForm() ? "form:" + (editingId() || "new") : "detail:" + s.skillsSelectedId()} preset={DETAIL_IN} testID="skill-pane-motion" class="flex-1 flex-col bg-surface" style={{ minWidth: 0, minHeight: 0 }}>
          <If when={loadingInitial()}>
            <View class="items-center justify-center py-16">
              <Text class="text-[12.5px] text-muted-foreground">{t("skills.loading")}</Text>
            </View>
          </If>

          <If when={!loadingInitial() && showForm()}>
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <EntryView preset={DETAIL_IN} class="flex-col gap-3 px-6 pt-4 pb-6">
                <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>
                  {editingId() !== null
                    ? editingBuiltin()
                      ? t("skills.customOverrideTitle", { id: editingId() || "" })
                      : t("skills.editSkillTitle", { id: editingId() || "" })
                    : t("skills.newSkill")}
                </Text>
                <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                  {editingBuiltin()
                    ? t("skills.overrideSaveDesc")
                    : t("skills.saveLocationDesc")}
                </Text>

                <Field label={editingId() !== null ? t("skills.skillIdLabelCannot") : t("skills.skillIdLabelLabel")}>
                  <NativeInput
                    value={formId()}
                    onChange={(e) => formId.set(e.value)}
                    readonly={editingId() !== null}
                    autoCorrect={false}
                    autoCapitalize="none"
                    placeholder={t("skills.idPlaceholder")}
                    accessibilityLabel={t("skills.skillIdLabelLabel")}
                    testID="skill-id"
                    style={{ height: 32 }}
                  />
                </Field>
                <Field label={t("common.shortDescription")}>
                  <Input
                    value={formDesc()}
                    onChange={(e) => formDesc.set(e.value)}
                    placeholder={t("skills.whenToUse")}
                    accessibilityLabel={t("skills.descriptionLabel")}
                    testID="skill-description"
                    style={{ height: 32 }}
                  />
                </Field>

                <Field label={t("skills.applicablePhasesHint")}>
                  <View class="flex-col gap-1.5">
                    <View class="flex-row items-center gap-1.5 flex-wrap">
                      <Each of={phaseChoices()} key={(p) => p}>
                        {(p) => (
                          <Btn
                            variant="pill"
                            active={formPhases().includes(p())}
                            style={{ height: 28 }}
                            onPress={() => togglePhase(p())}
                            testID={"skill-phase-" + p()}
                          >
                            <Text class="text-[11.5px]">{p() + " · " + phaseLabel(p())}</Text>
                          </Btn>
                        )}
                      </Each>
                    </View>
                    <Text class="text-[11px] text-faint" testID="skill-phases-summary">
                      {t("common.currentLabel") + (orderedPhases(formPhases()).join(", ") || t("mission.allPhasesEmpty"))}
                    </Text>
                  </View>
                </Field>

                <View class="flex-row gap-2.5">
                  <View class="flex-1">
                    <Field label={t("common.triggerMode")}>
                      <FormSelect
                        value={formManual() ? "manual" : "auto"}
                        items={[
                          { value: "auto", title: t("skills.autoInjectedOption") },
                          { value: "manual", title: t("skills.manualTriggerLabel") },
                        ]}
                        onChange={(v) => formManual.set(v === "manual")}
                        accessibilityLabel={t("skills.triggerMode")}
                        testID="skill-trigger-mode"
                      />
                    </Field>
                  </View>
                  <View class="flex-1">
                    <Field label={t("chat.contextBudgetRef")}>
                      <FormSelect
                        value={formMaxTokens()}
                        items={maxTokenOptions()}
                        onChange={(v) => formMaxTokens.set(v)}
                        accessibilityLabel={t("skills.contextBudgetLabel")}
                        testID="skill-max-tokens"
                      />
                    </Field>
                  </View>
                </View>

                <Field label={t("skills.requiredToolsLabelOptional")}>
                  <NativeInput
                    value={formTools()}
                    onChange={(e) => formTools.set(e.value)}
                    autoCorrect={false}
                    autoCapitalize="none"
                    placeholder={t("settings.toolExampleHint")}
                    accessibilityLabel={t("skills.requiredToolsLabelSkill")}
                    testID="skill-requires-tools"
                    style={{ height: 32 }}
                  />
                </Field>

                <Field label={t("skills.bodyLabel")}>
                  <NativeInput
                    value={formContent()}
                    onChange={(e) => formContent.set(e.value)}
                    placeholder={t("skills.instructionsPlaceholder")}
                    accessibilityLabel={t("skills.contentLabel")}
                    testID="skill-content"
                    multiline
                    autoCorrect={false}
                    autoCapitalize="none"
                    style={{ minHeight: 170, maxHeight: 280, paddingVertical: 8 }}
                  />
                </Field>

              </EntryView>
            </Scroll>
          </If>

          <If when={!loadingInitial() && showForm()}>
            <View class="flex-col gap-2 border-t border-border px-6 py-2.5" style={{ flexShrink: 0 }} testID="skill-form-footer">
              <If when={formError() !== ""}>
                <InlineAlert tone="danger" text={formError()} testID="skill-form-error" />
              </If>
              <View class="flex-row items-center justify-end gap-2">
                <Btn
                  variant="pill"
                  disabled={formSubmitting()}
                  onPress={() => mode.set("detail")}
                  testID="skill-cancel"
                >
                  <Text class="text-[12px] text-foreground">{t("action.cancel")}</Text>
                </Btn>
                <Btn variant="primary" disabled={busy()} onPress={() => void submitForm()} testID="skill-save">
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                    {formSubmitting() ? t("status.savingLabel") : t("action.saveSkill")}
                  </Text>
                </Btn>
              </View>
            </View>
          </If>

          <If when={!loadingInitial() && !showForm()}>
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <View class="flex-col gap-4 px-6 pt-4 pb-6">
                <If when={s.notice() !== ""}>
                  <InlineNotice message={() => s.notice()} />
                </If>
                <If when={selectedSkill() !== null}>
                  <SkillDetailPane
                    s={s}
                    skill={() => selectedSkill()!}
                    confirmDeleteId={confirmDeleteId}
                    deleteError={deleteError}
                    onSelectEdit={startEdit}
                    onSelectDuplicate={startDuplicate}
                    onUseInChat={useInChat}
                    onAskDelete={(id) => { confirmDeleteId.set(id); deleteError.set(""); }}
                    onCancelDelete={() => confirmDeleteId.set(null)}
                    onConfirmDelete={(skill) => void confirmDelete(skill)}
                  />
                </If>
              </View>
            </Scroll>
          </If>
        </SwitchView>
      </View>
    </View>
  );
}
