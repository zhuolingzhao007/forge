import { signal, Text, View } from "nsh";
import { t } from "../../i18n";
import { agentDomId } from "../../lib/agentLanes";
import type { AppState } from "../../store";
import { Input } from "../../ui/input";
import { Btn } from "../../ui/primitives";

/** Directed collaboration panel for messaging a specific slot or broadcasting during an org run. */
export function OrgCollabPanel(props: { state: AppState }) {
  const s = props.state;
  const msg = signal("");

  const slotsList = () => s.orgDraft()?.slots ?? [];

  const onSend = () => {
    const id = s.activeOrgMissionId();
    const text = msg();
    if (!id || !text.trim()) return;
    msg.set("");
    void s.sendCollabMessage(id, text);
  };

  return (
    <View
      testID="org-collab-panel"
      class="flex-col gap-2 rounded-[10px] border border-border bg-surface p-3 mx-3 mt-2"
    >
      <View class="flex-row flex-wrap items-center justify-between gap-2">
        <Text class="text-xs font-semibold text-foreground">{t("orgTeam.collabTitle")}</Text>
        <Btn
          size="xs"
          testID="org-collab-refresh"
          onPress={() => {
            const id = s.activeOrgMissionId();
            if (id) void s.loadCollabNotes(id);
          }}
        >
          <Text class="text-[11px]">{t("orgTeam.refresh")}</Text>
        </Btn>
      </View>

      <View class="flex-row flex-wrap items-center gap-1.5">
        <Btn
          size="xs"
          testID="org-collab-target-all"
          active={s.collabTargetSlot() === null}
          onPress={() => s.setCollabTarget(null)}
        >
          <Text class="text-[11px]">{t("orgTeam.collabAllTargets")}</Text>
        </Btn>
        <Each of={slotsList()} key={(sl) => sl.slotId}>
          {(slot) => (
            <Btn
              size="xs"
              testID={"org-collab-target-" + agentDomId(slot().slotId)}
              active={s.collabTargetSlot() === slot().slotId}
              onPress={() => s.setCollabTarget(slot().slotId)}
            >
              <Text class="text-[11px]">{slot().slotId}</Text>
            </Btn>
          )}
        </Each>
      </View>

      <View class="flex-row items-center gap-2">
        <View style={{ flex: 1, minWidth: 160 }}>
          <Input
            testID="org-collab-message-input"
            value={msg()}
            onChange={(e) => msg.set(e.value)}
            placeholder={t("orgTeam.collabMessagePlaceholder")}
            accessibilityLabel={t("orgTeam.collabMessagePlaceholder")}
            style={{ height: 28 }}
          />
        </View>
        <Btn size="sm" variant="primary" testID="org-collab-send" onPress={onSend}>
          <Text class="text-[12px] text-primary-foreground">{t("orgTeam.collabSend")}</Text>
        </Btn>
      </View>

      <View testID="org-collab-notes-list" class="flex-col gap-1">
        <Each of={s.collabNotes()} key={(n) => `${n.ts}-${n.toSlot}-${n.text}`}>
          {(note) => (
            <View class="flex-row flex-wrap gap-2 rounded-md bg-surface-2 px-2 py-1">
              <Text class="text-xs text-muted-foreground">{`${note().fromSlot ?? ""} → ${note().toSlot}`}</Text>
              <Text class="text-xs text-foreground">{note().text}</Text>
            </View>
          )}
        </Each>
      </View>

      <If when={s.collabLimitInbox().length > 0}>
        <View testID="org-collab-limit" class="rounded-md border border-warning bg-warning-weak px-2 py-1">
          <Text class="text-xs text-foreground">{t("orgTeam.peerLimitNotice")}</Text>
        </View>
      </If>
    </View>
  );
}
