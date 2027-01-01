import { Scroll, Text, View } from "nsh";
import { t } from "../../i18n";
import { agentDomId } from "../../lib/agentLanes";
import { canMoveOrgSlot } from "../../lib/orgDraft";
import type { AppState } from "../../store";
import { Disclosure } from "../../ui/Disclosure";
import { Input } from "../../ui/input";
import { Btn, Field } from "../../ui/primitives";

/** Inspector for editing the currently selected slot in the draft org chart. */
export function OrgSlotInspector(props: { state: AppState }) {
  const s = props.state;
  const slot = () => s.selectedSlot()!;

  const agentLabel = () => {
    const current = slot();
    const preset = s.agents().find((a) => a.id === current.agentId);
    if (preset) return preset.name;
    const info = s.orgTeamDetail()?.slots.find((item) => item.slotId === current.slotId || item.agentId === current.agentId);
    return info?.agentName ?? current.agentId;
  };

  const parentOptions = () => {
    const draft = s.orgDraft();
    const current = slot();
    if (!draft) return [];
    return draft.slots.filter((item) => item.slotId !== current.slotId && canMoveOrgSlot(draft, current.slotId, item.slotId));
  };

  return (
    <If when={s.selectedSlot() !== null && s.orgDraft() !== null}>
      <View testID="org-slot-inspector" class="flex-col border-l border-border bg-surface" style={{ width: 300, flexShrink: 0, minHeight: 0 }}>
        <View class="flex-row items-center justify-between gap-2 border-b border-border px-3 py-2.5">
          <Text class="text-xs text-foreground font-semibold truncate flex-1">{agentLabel()}</Text>
          <Text class="text-[11px] text-muted-foreground">{t("orgTeam.agentLabel")}</Text>
        </View>

        <Scroll class="flex-1" style={{ minHeight: 0 }}>
          <View class="flex-col gap-2.5 p-3">
            <Field label={t("orgTeam.slotIdLabel")}>
              <Input
                testID="org-slot-id-input"
                value={slot().slotId}
                onChange={() => {}}
                style={{ height: 30 }}
              />
            </Field>

            <Field label={t("orgTeam.agentLabel")}>
              <View class="flex-col gap-1.5">
                <View class="flex-row items-center justify-between gap-2">
                  <Text class="text-xs text-foreground flex-1 truncate">{agentLabel()}</Text>
                  <Btn testID="org-slot-agent-toggle" size="xs" onPress={() => s.setOrgAgentPickerOpen(!s.orgAgentPickerOpen())}>
                    <Text class="text-[11px]">{t("orgTeam.chooseAgent")}</Text>
                  </Btn>
                </View>
                <Disclosure open={s.orgAgentPickerOpen()} testID="org-slot-agent-disclosure">
                  <View class="flex-col gap-1 rounded-md border border-border bg-background p-1.5">
                    <Each of={s.agents()} key={(agent) => agent.id}>
                      {(agent) => (
                        <Btn
                          testID={"org-slot-agent-option-" + agentDomId(agent().id)}
                          size="xs"
                          variant="item"
                          onPress={() => s.setSelectedSlotAgent(agent().id)}
                        >
                          <Text class="text-[11.5px] text-foreground">{agent().name}</Text>
                        </Btn>
                      )}
                    </Each>
                  </View>
                </Disclosure>
              </View>
            </Field>

            <Field label={t("orgTeam.responsibilityLabel")}>
              <Input
                testID="org-slot-responsibility-input"
                value={slot().responsibility}
                onChange={(e) => s.setOrgSlotResponsibility(e.value)}
                placeholder={t("orgTeam.responsibilityPlaceholder")}
                style={{ height: 30 }}
              />
            </Field>

            <Field label={t("orgTeam.maxSwarmLabel")}>
              <Input
                testID="org-slot-max-swarm-input"
                value={s.orgMaxSwarmText()}
                onChange={(e) => s.onOrgMaxSwarmInput(e.value)}
                style={{ height: 30 }}
              />
            </Field>

            <Field label={t("orgTeam.parentLabel")}>
              <View class="flex-row flex-wrap gap-1.5">
                <Btn
                  testID="org-slot-parent-root"
                  size="xs"
                  active={slot().parentSlot === null}
                  onPress={() => s.moveSelectedSlotParent(null)}
                >
                  <Text class="text-[11px]">{t("orgTeam.rootParentLabel")}</Text>
                </Btn>
                <Each of={parentOptions()} key={(item) => item.slotId}>
                  {(item) => (
                    <Btn
                      testID={"org-slot-parent-option-" + agentDomId(item().slotId)}
                      size="xs"
                      active={slot().parentSlot === item().slotId}
                      onPress={() => s.moveSelectedSlotParent(item().slotId)}
                    >
                      <Text class="text-[11px]">{item().slotId}</Text>
                    </Btn>
                  )}
                </Each>
              </View>
            </Field>

            <View class="flex-row items-center gap-2 pt-1">
              <Btn testID="org-add-child-slot" size="sm" onPress={() => s.addOrgChildSlot()}>
                <Text class="text-[11.5px]">{t("orgTeam.addChildSlot")}</Text>
              </Btn>
              <Btn testID="org-slot-delete" size="sm" variant="danger" onPress={() => s.deleteSelectedOrgSlot()}>
                <Text class="text-[11.5px]">{t("orgTeam.deleteSlot")}</Text>
              </Btn>
            </View>
          </View>
        </Scroll>
      </View>
    </If>
  );
}
