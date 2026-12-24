import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import type { SkillInfo } from "../types";
import { Btn, Chip, FormSelect, inputClass } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";

function preview(text: string): string {
  const trimmed = text.trim();
  return trimmed.length > 420 ? trimmed.slice(0, 420) + "…" : trimmed;
}

/** Skills settings section: list effective skills, create/edit overlay skills in the data dir, delete overlays. */
export function SkillsView(props: { state: AppState }) {
  const s = props.state;
  const editingId = signal<string | null>(null);
  const id = signal("");
  const description = signal("");
  const phases = signal("");
  const content = signal("");
  const manual = signal(false);

  const resetForm = () => {
    editingId.set(null);
    id.set("");
    description.set("");
    phases.set("");
    content.set("");
    manual.set(false);
  };

  const editSkill = (skill: SkillInfo) => {
    editingId.set(skill.id);
    id.set(skill.id);
    description.set(skill.description);
    phases.set((skill.phases || []).join(", "));
    content.set(skill.content);
    manual.set(skill.manual === true);
  };

  const submit = async () => {
    const ok = await s.saveSkill({
      id: id().trim(),
      description: description().trim(),
      content: content(),
      phases: phases()
        .split(",")
        .map((p) => p.trim())
        .filter(Boolean),
      manual: manual(),
    });
    if (ok) resetForm();
  };

  return (
    <SettingsPage
      title="技能"
      description={`${s.skills().length} 个技能 · 内置 + 数据目录覆盖`}
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
          <View class="flex-row items-center gap-2">
            <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
              {editingId() ? `编辑技能 · ${editingId()}` : "新建技能"}
            </Text>
            <View class="flex-1" />
            <If when={editingId() !== null}>
              <Btn variant="pill" onPress={resetForm} testID="skill-cancel">
                <Text class="text-[11.5px] text-foreground">取消编辑</Text>
              </Btn>
            </If>
          </View>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            保存会写入数据目录的 skills/&lt;id&gt;/；相同 id 会覆盖内置技能（删除覆盖后恢复内置）。phases 用逗号分隔，留空表示所有阶段可用；需要主动触发的技能请选「仅手动」，在对话框输入 / 选择。
          </Text>
          <View class="flex-row gap-2">
            <Input
              value={id()}
              onChange={(e) => id.set(e.value)}
              placeholder="技能 id，例如 my-review"
              accessibilityLabel="技能 id"
              testID="skill-id"
              class={inputClass}
              style={{ height: 36, flex: 1 }}
            />
            <Input
              value={phases()}
              onChange={(e) => phases.set(e.value)}
              placeholder="phases（可选），例如 implement, review"
              accessibilityLabel="技能适用阶段"
              testID="skill-phases"
              class={inputClass}
              style={{ height: 36, flex: 1 }}
            />
          </View>
          <Input
            value={description()}
            onChange={(e) => description.set(e.value)}
            placeholder="一句话描述"
            accessibilityLabel="技能描述"
            testID="skill-description"
            class={inputClass}
            style={{ height: 36 }}
          />
          <View class="flex-row items-center gap-2">
            <Text class="text-[12px] text-muted-foreground" style={{ width: 64, flexShrink: 0 }}>触发方式</Text>
            <View style={{ width: 220 }}>
              <FormSelect
                value={manual() ? "manual" : "auto"}
                items={[
                  { value: "auto", title: "自动（按阶段/Agent 注入）" },
                  { value: "manual", title: "仅手动（输入 / 选择触发）" },
                ]}
                onChange={(v) => manual.set(v === "manual")}
                accessibilityLabel="技能触发方式"
                testID="skill-trigger-mode"
              />
            </View>
          </View>
          <Input
            value={content()}
            onChange={(e) => content.set(e.value)}
            placeholder="技能正文（Markdown 步骤/检查清单）…"
            accessibilityLabel="技能内容"
            testID="skill-content"
            multiline
            class={inputClass}
            style={{ minHeight: 150, maxHeight: 300, paddingVertical: 8 }}
          />
          <View class="flex-row items-center justify-end gap-2">
            <Btn
              variant="primary"
              disabled={s.skillsBusy() || id().trim() === "" || content().trim() === ""}
              onPress={() => void submit()}
              testID="skill-save"
            >
              <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                {s.skillsBusy() ? "保存中…" : "保存技能"}
              </Text>
            </Btn>
          </View>
        </View>

        <If when={!s.skillsBusy() && s.skills().length === 0}>
          <Text class="text-[12.5px] text-muted-foreground">还没有技能。</Text>
        </If>
        <Each of={s.skills()} key={(skill) => skill.id}>
          {(skill) => (
            <View
              class={
                "flex-col gap-2 rounded-[10px] border bg-surface px-3.5 py-3 " +
                (s.skillsSelectedId() === skill().id ? "border-primary" : "border-border")
              }
            >
              <View class="flex-row items-center gap-2">
                <View class="text-accent">
                  <Icon name="sparkles" size={14} />
                </View>
                <Text class="font-mono text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
                  {skill().id}
                </Text>
                <Text class="text-[11px] text-faint">v{skill().version}</Text>
                <Chip
                  label={skill().source === "overlay" ? "数据目录" : "内置"}
                  tone={skill().source === "overlay" ? "accent" : "default"}
                />
                <If when={skill().source === "overlay" && skill().builtin}>
                  <Chip label="覆盖内置" tone="warning" />
                </If>
                <Chip
                  label={skill().manual ? `仅手动 · /${skill().id}` : "自动"}
                  tone={skill().manual ? "warning" : "default"}
                />
                <View class="flex-1" />
                <Btn
                  variant="pill"
                  active={s.skillsSelectedId() === skill().id}
                  onPress={() => s.selectSkill(s.skillsSelectedId() === skill().id ? null : skill().id)}
                  testID={"skill-select-" + skill().id}
                >
                  <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {s.skillsSelectedId() === skill().id ? "收起" : "预览"}
                  </Text>
                </Btn>
                <Btn variant="pill" onPress={() => editSkill(skill())} testID={"skill-edit-" + skill().id}>
                  <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 550 }}>编辑</Text>
                </Btn>
                <If when={skill().source === "overlay"}>
                  <Btn
                    variant="pill"
                    disabled={s.skillsBusy()}
                    onPress={() => void s.deleteSkill(skill().id)}
                    testID={"skill-delete-" + skill().id}
                  >
                    <Text class="text-[11.5px] text-danger" style={{ fontWeight: 550 }}>
                      {skill().builtin ? "删除覆盖" : "删除"}
                    </Text>
                  </Btn>
                </If>
              </View>
              <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                {skill().description || "（无描述）"}
              </Text>
              <If when={(skill().phases || []).length > 0}>
                <View class="flex-row items-center gap-1.5">
                  <Text class="text-[11px] text-faint">阶段</Text>
                  <Each of={skill().phases} key={(p) => p}>
                    {(p) => <Chip label={p()} />}
                  </Each>
                </View>
              </If>
              <If
                when={s.skillsSelectedId() === skill().id}
                else={
                  <View class="rounded-[7px] border border-border bg-surface-2 px-2.5 py-2">
                    <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 17 }}>
                      {preview(skill().content)}
                    </Text>
                  </View>
                }
              >
                <View class="flex-col gap-1.5 border-t border-border pt-2" testID={"skill-detail-" + skill().id}>
                  <Text class="text-[11.5px] text-muted-foreground">
                    阶段：{(skill().phases || []).length > 0 ? skill().phases.join(", ") : "所有阶段"}
                  </Text>
                  <Text class="text-[11.5px] text-muted-foreground">
                    依赖工具：{(skill().requiresTools || []).length > 0 ? skill().requiresTools.join(", ") : "无"}
                  </Text>
                  <Text class="text-[11.5px] text-muted-foreground">
                    上下文上限：{skill().maxContextTokens} tokens
                  </Text>
                  <Text class="text-[11px] text-faint pt-0.5">技能内容 · 完整内容</Text>
                  <View class="rounded-[7px] border border-border bg-surface-2 px-2.5 py-2">
                    <Text class="font-mono text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
                      {skill().content}
                    </Text>
                  </View>
                </View>
              </If>
            </View>
          )}
        </Each>
      </View>
    </SettingsPage>
  );
}
