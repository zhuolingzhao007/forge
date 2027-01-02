import { Text, View } from "nsh";
import type { AppState } from "../../store";
import type { RoleOutputKindValue, RoleWriteModeValue } from "../../types/agentTeam";
import { Dialog } from "../../ui/overlays";
import { Btn, Chip, Field, SegmentedChoice, Switch } from "../../ui/primitives";
import { Input, Textarea } from "../../ui/input";
import { t } from "../../i18n";

const errorMessage = (err: unknown): string => (err instanceof Error ? err.message : String(err));

export function RoleEditorDialog(props: { state: AppState }) {
  const s = props.state;
  const name = s.roleDraftName;
  const description = s.roleDraftDescription;
  const instructions = s.roleDraftInstructions;
  const roleWrite = s.roleDraftRoleWrite;
  const outputKind = s.roleDraftOutputKind;
  const thinkingLevel = s.roleDraftThinkingLevel;
  const canDelegate = s.roleDraftCanDelegate;
  const baseRevision = s.roleDraftBaseRevision;
  const saving = s.roleEditorSaving;
  const error = s.roleEditorError;

  const onSave = async () => {
    if (saving()) return;
    const trimmedName = name().trim();
    const trimmedInstructions = instructions().trim();
    if (!trimmedName || !trimmedInstructions) {
      s.setRoleEditorError(t("agentLanes.errorRequired"));
      return;
    }
    s.setRoleEditorSaving(true);
    s.setRoleEditorError("");
    const agentId = s.roleEditorAgentId();
    try {
      await s.saveRole({
        ...(agentId ? { id: agentId, baseRevision: baseRevision() } : {}),
        name: trimmedName,
        description: description().trim(),
        instructions: instructions(),
        roleWrite: roleWrite() === "inherit" ? null : (roleWrite() as RoleWriteModeValue),
        outputKind: outputKind() as RoleOutputKindValue,
        thinkingLevel: thinkingLevel(),
        canDelegate: canDelegate(),
      });
      s.setRoleEditorSaving(false);
      s.closeRoleEditor();
    } catch (err) {
      s.setRoleEditorError(t("agentLanes.errorSaveFailed", { message: errorMessage(err) }));
      s.setRoleEditorSaving(false);
    }
  };

  const onDuplicate = async () => {
    if (saving()) return;
    const agentId = s.roleEditorAgentId();
    if (!agentId) return;
    s.setRoleEditorSaving(true);
    s.setRoleEditorError("");
    try {
      await s.duplicateRole(agentId);
      s.setRoleEditorSaving(false);
      s.closeRoleEditor();
    } catch (err) {
      s.setRoleEditorError(errorMessage(err));
      s.setRoleEditorSaving(false);
    }
  };

  const onArchive = async () => {
    if (saving()) return;
    const agentId = s.roleEditorAgentId();
    if (!agentId) return;
    s.setRoleEditorSaving(true);
    s.setRoleEditorError("");
    try {
      await s.archiveRole(agentId);
      s.setRoleEditorSaving(false);
    } catch (err) {
      s.setRoleEditorError(errorMessage(err));
      s.setRoleEditorSaving(false);
    }
  };

  const currentAgentId = () => s.roleEditorAgentId();
  const close = () => {
    if (!saving()) s.closeRoleEditor();
  };

  return (
    <Dialog
      open={s.roleEditorOpen()}
      role="dialog"
      accessibilityLabel={currentAgentId() ? t("agentLanes.editorTitleEdit") : t("agentLanes.editorTitleNew")}
      style={{ flex: 1 }}
      onOpenChange={(e) => {
        if (!e.open) close();
      }}
      onCancel={close}
    >
      <View class="fixed inset-0" style={{ backgroundColor: "rgba(16,24,40,0.35)" }} onPress={close} />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View
          testID="role-editor-dialog"
          class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{ width: 620, maxWidth: "94%", maxHeight: "90%" }}
        >
          <View class="flex-row items-center justify-between gap-2 border-b border-border px-4 py-3">
            <Text class="text-sm text-foreground font-semibold">
              {currentAgentId() ? t("agentLanes.editorTitleEdit") : t("agentLanes.editorTitleNew")}
            </Text>
            <View class="flex-row items-center gap-2">
              <If when={currentAgentId() !== null}>
                <Chip label={t("agentLanes.roleFixedLabel")} tone="accent" />
              </If>
            </View>
          </View>

          <View class="flex-col gap-3 px-4 py-3" style={{ overflow: "visible" }}>
            <Field label={t("agentLanes.nameLabel")}>
              <Input
                value={name()}
                onChange={(e) => s.patchRoleDraft({ name: e.value })}
                placeholder={t("agentLanes.namePlaceholder")}
                accessibilityLabel={t("agentLanes.nameLabel")}
                testID="role-editor-name"
                style={{ height: 32 }}
              />
            </Field>
            <Field label={t("agentLanes.descriptionLabel")}>
              <Input
                value={description()}
                onChange={(e) => s.patchRoleDraft({ description: e.value })}
                placeholder={t("agentLanes.descriptionPlaceholder")}
                accessibilityLabel={t("agentLanes.descriptionLabel")}
                testID="role-editor-description"
                style={{ height: 32 }}
              />
            </Field>
            <Field label={t("agentLanes.instructionsLabel")}>
              <Textarea
                value={instructions()}
                onChange={(e) => s.patchRoleDraft({ instructions: e.value })}
                placeholder={t("agentLanes.instructionsPlaceholder")}
                accessibilityLabel={t("agentLanes.instructionsLabel")}
                testID="role-editor-instructions"
                style={{ height: 112, paddingVertical: 8 }}
              />
            </Field>

            <Field label={t("agentLanes.writeLabel")}>
              <SegmentedChoice
                label={t("agentLanes.writeLabel")}
                testIDPrefix="role-editor-write"
                value={roleWrite()}
                onChange={(value) => s.patchRoleDraft({ roleWrite: value })}
                options={[
                  { value: "inherit", label: t("agentLanes.writeInherit") },
                  { value: "readOnly", label: t("agentLanes.writeReadOnly") },
                  { value: "taskScope", label: t("agentLanes.writeTaskScope") },
                  { value: "workspace", label: t("agentLanes.writeWorkspace") },
                  { value: "land", label: t("agentLanes.writeLand") },
                ]}
              />
            </Field>
            <Field label={t("agentLanes.outputLabel")}>
              <SegmentedChoice
                label={t("agentLanes.outputLabel")}
                testIDPrefix="role-editor-output"
                value={outputKind()}
                onChange={(value) => s.patchRoleDraft({ outputKind: value })}
                options={[
                  { value: "patch", label: t("agentLanes.outputPatch") },
                  { value: "report", label: t("agentLanes.outputReport") },
                  { value: "spec", label: t("agentLanes.outputSpec") },
                  { value: "triage", label: t("agentLanes.outputTriage") },
                  { value: "review", label: t("agentLanes.outputReview") },
                ]}
              />
            </Field>
            <Field label={t("agentLanes.thinkingLabel")}>
              <SegmentedChoice
                label={t("agentLanes.thinkingLabel")}
                testIDPrefix="role-editor-thinking"
                value={thinkingLevel()}
                onChange={(value) => s.patchRoleDraft({ thinkingLevel: value })}
                options={[
                  { value: "low", label: t("agentLanes.thinkingLow") },
                  { value: "medium", label: t("agentLanes.thinkingMedium") },
                  { value: "high", label: t("agentLanes.thinkingHigh") },
                ]}
              />
            </Field>

            <View class="flex-row items-center justify-between py-1">
              <Text class="text-[12px] text-foreground font-medium">{t("agentLanes.canDelegateLabel")}</Text>
              <Switch
                checked={canDelegate()}
                onChange={(value) => s.patchRoleDraft({ canDelegate: value })}
                label={t("agentLanes.canDelegateLabel")}
                testID="role-editor-can-delegate"
              />
            </View>

            <If when={error() !== ""}>
              <View class="rounded-[8px] border border-danger bg-danger-weak px-2.5 py-2">
                <Text testID="role-editor-error" class="text-xs text-danger" style={{ width: "100%" }}>{error()}</Text>
              </View>
            </If>
          </View>

          <View class="flex-row items-center justify-between gap-2 border-t border-border px-4 py-3">
            <View class="flex-row items-center gap-2">
              <If when={currentAgentId() !== null && !(currentAgentId() || "").startsWith("builtin:")}>
                <Btn variant="danger" disabled={saving()} testID="role-editor-archive" onPress={() => void onArchive()}>
                  <Text class="text-xs font-medium">{saving() ? t("agentLanes.archiving") : t("agentLanes.archive")}</Text>
                </Btn>
              </If>
              <If when={currentAgentId() !== null}>
                <Btn variant="default" disabled={saving()} testID="role-editor-duplicate" onPress={() => void onDuplicate()}>
                  <Text class="text-xs text-foreground">{saving() ? t("agentLanes.duplicating") : t("agentLanes.duplicate")}</Text>
                </Btn>
              </If>
            </View>
            <View class="flex-row items-center gap-2">
              <Btn variant="default" disabled={saving()} testID="role-editor-close" onPress={close}>
                <Text class="text-xs text-foreground font-medium">{t("agentLanes.close")}</Text>
              </Btn>
              <Btn variant="primary" disabled={saving()} testID="role-editor-save" onPress={() => void onSave()}>
                <Text class="text-xs text-primary-foreground font-medium">
                  {saving() ? t("agentLanes.saving") : t("agentLanes.save")}
                </Text>
              </Btn>
            </View>
          </View>
        </View>
      </View>
    </Dialog>
  );
}
