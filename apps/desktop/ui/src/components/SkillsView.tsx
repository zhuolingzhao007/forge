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
            label={props.skill().source === "overlay" ? "数据目录" : "内置"}
            tone={props.skill().source === "overlay" ? "accent" : "default"}
          />
          <If when={props.skill().source === "overlay" && props.skill().builtin}>
            <Chip label="覆盖内置" tone="warning" />
          </If>
          <Chip
            label={props.skill().manual ? `仅手动 · /${props.skill().id}` : "自动"}
            tone={props.skill().manual ? "warning" : "default"}
          />
        </View>
        <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {props.skill().description || "（无描述）"}
        </Text>
      </View>

      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Btn variant="pill" onPress={() => props.onSelectEdit(props.skill())} testID={"skill-edit-" + props.skill().id}>
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
            {props.skill().source === "overlay" ? "编辑" : "自定义覆盖"}
          </Text>
        </Btn>
        <Btn variant="pill" onPress={() => props.onSelectDuplicate(props.skill())} testID="skill-duplicate">
          <Text class="text-[11.5px] text-foreground">复制为新技能</Text>
        </Btn>
        <Btn
          variant="pill"
          onPress={() => props.onUseInChat(props.skill())}
          accessibilityLabel={`在对话输入框插入 /${props.skill().id}`}
          testID="skill-use-in-chat"
        >
          <Icon name="message-square" size={12} />
          <Text class="text-[11.5px] text-foreground">在对话中使用</Text>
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
                  {props.skill().builtin ? "删除覆盖" : "删除"}
                </Text>
              </Btn>
            }
          >
            <InlineConfirm
              prompt={props.skill().builtin ? `删除覆盖并恢复内置「${props.skill().id}」？` : `删除「${props.skill().id}」？`}
              confirmLabel={props.skill().builtin ? "恢复内置" : "删除"}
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
        title="触发与适用范围"
        footnote={
          props.skill().manual
            ? `在对话框输入 /${props.skill().id} 选择并发送即可调用（放在消息开头的 /技能id 会被解析为显式技能）。`
            : "普通对话默认从 chat 和 implement 阶段各取第 1 个自动技能；团队任务按任务类型取对应阶段的第 1 个自动技能。若被同名覆盖或 Agent 指定技能，以实际选择为准。"
        }
      >
        <SettingRow
          label={`阶段：${props.skill().phases.length > 0 ? props.skill().phases.join(", ") : "所有阶段"}`}
          description="标记该技能适用的运行阶段（phases 为空表示所有阶段匹配）"
        >
          <View class="flex-row items-center gap-1 flex-wrap">
            <If when={props.skill().phases.length > 0} else={<Chip label="全部" />}>
              <Each of={props.skill().phases} key={(p) => p}>
                {(p) => <Chip label={p() + " · " + phaseLabel(p())} />}
              </Each>
            </If>
          </View>
        </SettingRow>
        <SettingRow
          label={`依赖工具：${props.skill().requiresTools.length > 0 ? props.skill().requiresTools.join(", ") : "无"}`}
          description="manifest 声明的依赖工具（元数据记录）"
          divided
        />
        <SettingRow
          label={`上下文上限：${props.skill().maxContextTokens} tokens`}
          description="manifest 预算参考值（注入时按整体上下文预算组装，不截断正文）"
          divided
        />
      </GroupSection>

      <GroupSection
        title="完整内容"
        footnote="同名数据目录技能会覆盖内置资源；删除覆盖后自动恢复内置版本。"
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
    return base.map((v) => ({ value: v, title: `${v} tokens${v === "1500" ? "（默认）" : ""}` }));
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
      formError.set(`技能 ${id} 已存在：请在左侧选中它后点「编辑」或「自定义覆盖」，或换一个 id`);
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
      formError.set(res.error || "保存技能失败");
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
      deleteError.set(res.error || "删除技能失败");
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
          <Text class="text-[16px] text-foreground" style={{ fontWeight: 650 }}>技能</Text>
          <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
            {`${s.skills().length} 个技能 · 内置 + 数据目录覆盖`}
          </Text>
        </View>
        <Btn variant="primary" onPress={startNew} testID="skill-new">
          <Icon name="plus" size={12} />
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>新建技能</Text>
        </Btn>
      </View>

      <View class="flex-1 flex-row" style={{ minHeight: 0, minWidth: 0 }}>
        <View class="flex-col border-r border-border bg-surface-2" style={{ width: 224, flexShrink: 0 }}>
          <View class="flex-col gap-2 border-b border-border px-2.5 pt-2.5 pb-2" style={{ flexShrink: 0 }}>
            <Input
              value={query()}
              onChange={(e) => query.set(e.value)}
              placeholder="搜索 id、描述、阶段…"
              accessibilityLabel="搜索技能"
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
                <Text class="text-[11px]">全部</Text>
              </Btn>
              <Btn
                variant="pill"
                active={sourceFilter() === "builtin"}
                class="flex-1"
                style={{ height: 26 }}
                onPress={() => sourceFilter.set("builtin")}
                testID="skill-filter-builtin"
              >
                <Text class="text-[11px]">内置</Text>
              </Btn>
              <Btn
                variant="pill"
                active={sourceFilter() === "overlay"}
                class="flex-1"
                style={{ height: 26 }}
                onPress={() => sourceFilter.set("overlay")}
                testID="skill-filter-overlay"
              >
                <Text class="text-[11px]">自定义</Text>
              </Btn>
            </View>
            <If when={query().trim() !== "" || sourceFilter() !== "all"}>
              <Text class="text-[10.5px] text-faint px-0.5">
                {`显示 ${visibleSkills().length} / ${s.skills().length} 个技能`}
              </Text>
            </If>
          </View>

          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <SwitchView identity={sourceFilter() + ":" + visibleSkills().map((skill) => skill.id).join("|")} preset={DETAIL_IN} testID="skill-results-motion" class="flex-col gap-[2px] p-1.5">
              <If when={visibleSkills().length === 0}>
                <Text class="px-2 py-3 text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                  {s.skills().length === 0
                    ? s.skillsBusy()
                      ? "正在读取技能…"
                      : "还没有技能，点右上角「新建技能」创建。"
                    : "没有匹配筛选条件的技能。"}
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
                          <Chip label="手动" tone="warning" />
                        </If>
                        <If when={skill().source === "overlay" && skill().builtin}>
                          <Chip label="覆盖" tone="accent" />
                        </If>
                      </View>
                      <Text class="text-[11px] text-muted-foreground truncate">
                        {(skill().source === "builtin" ? "内置" : "数据目录") +
                          " · " +
                          (skill().phases.length > 0 ? skill().phases.join(", ") : "所有阶段")}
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
              <Text class="text-[12.5px] text-muted-foreground">正在读取技能…</Text>
            </View>
          </If>

          <If when={!loadingInitial() && showForm()}>
            <Scroll class="flex-1" style={{ minHeight: 0 }}>
              <EntryView preset={DETAIL_IN} class="flex-col gap-3 px-6 pt-4 pb-6">
                <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>
                  {editingId() !== null
                    ? editingBuiltin()
                      ? `自定义覆盖内置技能 · ${editingId()}`
                      : `编辑技能 · ${editingId()}`
                    : "新建技能"}
                </Text>
                <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
                  {editingBuiltin()
                    ? "保存会写入数据目录的同名覆盖技能，不修改内置资源；之后可在详情页用「删除覆盖」恢复内置。"
                    : "保存写入数据目录的 skills/<id>/；输入 /技能id 发送可手动触发（不受自动阶段限制）。"}
                </Text>

                <Field label={editingId() !== null ? "技能 id（编辑时不可改名）" : "技能 id"}>
                  <NativeInput
                    value={formId()}
                    onChange={(e) => formId.set(e.value)}
                    readonly={editingId() !== null}
                    autoCorrect={false}
                    autoCapitalize="none"
                    placeholder="技能 id，例如 my-review"
                    accessibilityLabel="技能 id"
                    testID="skill-id"
                    style={{ height: 32 }}
                  />
                </Field>
                <Field label="一句话描述">
                  <Input
                    value={formDesc()}
                    onChange={(e) => formDesc.set(e.value)}
                    placeholder="什么时候使用这个技能"
                    accessibilityLabel="技能描述"
                    testID="skill-description"
                    style={{ height: 32 }}
                  />
                </Field>

                <Field label="适用阶段（勾选生效阶段；全部不勾选 = 所有阶段可用）">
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
                      {`当前：${orderedPhases(formPhases()).join(", ") || "所有阶段（phases 为空）"}`}
                    </Text>
                  </View>
                </Field>

                <View class="flex-row gap-2.5">
                  <View class="flex-1">
                    <Field label="触发方式">
                      <FormSelect
                        value={formManual() ? "manual" : "auto"}
                        items={[
                          { value: "auto", title: "自动（按阶段/Agent 注入）" },
                          { value: "manual", title: "仅手动（输入 / 选择触发）" },
                        ]}
                        onChange={(v) => formManual.set(v === "manual")}
                        accessibilityLabel="技能触发方式"
                        testID="skill-trigger-mode"
                      />
                    </Field>
                  </View>
                  <View class="flex-1">
                    <Field label="上下文预算参考">
                      <FormSelect
                        value={formMaxTokens()}
                        items={maxTokenOptions()}
                        onChange={(v) => formMaxTokens.set(v)}
                        accessibilityLabel="技能上下文预算"
                        testID="skill-max-tokens"
                      />
                    </Field>
                  </View>
                </View>

                <Field label="依赖工具（可选，逗号分隔；元数据记录，不限制其他工具调用）">
                  <NativeInput
                    value={formTools()}
                    onChange={(e) => formTools.set(e.value)}
                    autoCorrect={false}
                    autoCapitalize="none"
                    placeholder="例如 read_file, edit_file"
                    accessibilityLabel="技能依赖工具"
                    testID="skill-requires-tools"
                    style={{ height: 32 }}
                  />
                </Field>

                <Field label="技能正文（Markdown 步骤/检查清单）">
                  <NativeInput
                    value={formContent()}
                    onChange={(e) => formContent.set(e.value)}
                    placeholder="技能正文（Markdown 步骤/检查清单）…"
                    accessibilityLabel="技能内容"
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
                  <Text class="text-[12px] text-foreground">取消</Text>
                </Btn>
                <Btn variant="primary" disabled={busy()} onPress={() => void submitForm()} testID="skill-save">
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                    {formSubmitting() ? "保存中…" : "保存技能"}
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
