import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { StoreCore } from "../state/core";
import type { LabState } from "../state/lab";
import { relativeTime } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";
import { t, msgKey, type MessageKey } from "../i18n";

const STATUS_LABELS: Record<string, MessageKey> = {
  created: msgKey("evolution.candidateCreated"),
  materialized: msgKey("status.materialized"),
  built: msgKey("status.built"),
  failed: msgKey("status.buildFailed"),
  evaluated: msgKey("status.evaluated"),
  promoted: msgKey("status.published"),
  rejected: msgKey("status.rejected"),
  candidate: msgKey("status.pendingRelease"),
  active: msgKey("status.active"),
  retired: msgKey("status.retired"),
};

const statusLabel = (status: string) => STATUS_LABELS[status] ? t(STATUS_LABELS[status]) : status;
const statusTone = (status: string) =>
  status === "built" || status === "evaluated" || status === "promoted" || status === "active"
    ? "success"
    : status === "failed" || status === "rejected"
      ? "danger"
      : status === "candidate"
        ? "warning"
        : "default";

export function LabView(props: { state: LabState & Pick<StoreCore, "notice"> }) {
  const s = props.state;
  const activeRevision = (targetId: string) =>
    s.labActive().find((ptr) => ptr.target_id === targetId)?.active_revision;
  return (
    <SettingsPage
      title={t("lab.experimentalReleasesTitle")}
      description={t("lab.candidatesBundlesCount", { a: s.labCandidates().length, b: s.labBundles().length })}
    >
      <InlineNotice message={() => s.notice()} />
      <View testID="lab-content-motion" class="flex-col gap-3.5">
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn variant="primary" disabled={s.labBusy()} onPress={() => void s.createLabCandidate()} testID="lab-create">
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.createCandidateFromSnapshot")}</Text>
          </Btn>
          <Btn variant="pill" disabled={s.labBusy()} onPress={() => void s.loadLab()} testID="lab-refresh">
            <Icon name="refresh-cw" size={13} />
            <Text class="text-[12px]">{t("action.refresh")}</Text>
          </Btn>
        </View>
        <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {t("lab.evolutionScopeDesc")}
        </Text>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>{t("evolution.candidatesTab")}</Text>
          <If when={s.labCandidates().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              {t("lab.noCandidatesDesc")}
            </Text>
          </If>
          <Each of={s.labCandidates()} key={(c) => c.id}>
            {(candidate, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><SwitchView identity={candidate().status} preset={DETAIL_IN} class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <View class="flex-row items-center gap-2">
                  <Chip label={statusLabel(candidate().status)} tone={statusTone(candidate().status)} />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{candidate().id.slice(0, 8)}</Text>
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                    {t("lab.basedOnSnapshot", { id: candidate().base_snapshot_id.slice(0, 8) })}
                    {candidate().layer_id ? t("lab.layerBadge", { id: String(candidate().layer_id).slice(0, 8) }) : ""}
                  </Text>
                  <Text class="text-[11px] text-faint">{relativeTime(candidate().updated_at)}</Text>
                </View>
                <If when={
                  ["created", "materialized", "failed", "built"].includes(candidate().status) &&
                  !candidate().slot_path.includes("/evolution-code-build/") &&
                  !s.labBundles().some((bundle) => bundle.candidate_id === candidate().id)
                }>
                  <Btn
                    variant="pill"
                    disabled={s.labBusy()}
                    onPress={() => void s.buildLabCandidate(candidate().id)}
                    testID={"lab-build-" + candidate().id}
                  >
                    <Text class="text-[12px]">{t("lab.buildAndBundle")}</Text>
                  </Btn>
                </If>
                <If when={candidate().manifest?.build?.exit_code !== undefined}>
                  <Text class="text-[11px] text-faint">
                    {t("lab.buildExit", { code: String(candidate().manifest?.build?.exit_code) })}
                    {candidate().manifest?.build?.sandboxed ? t("mission.sandboxedTag") : t("lab.unsandboxed")}
                  </Text>
                </If>
              </SwitchView></EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>{t("evolution.runtimeBundles")}</Text>
          <If when={s.labBundles().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              {t("evolution.emptyBundles")}
            </Text>
          </If>
          <Each of={s.labBundles()} key={(b) => b.id}>
            {(bundle, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><SwitchView identity={bundle().status} preset={DETAIL_IN} class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <View class="flex-row items-center gap-2">
                  <Chip label={statusLabel(bundle().status)} tone={statusTone(bundle().status)} />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {bundle().target_id}#{bundle().revision} · {bundle().version}
                  </Text>
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">{bundle().label}</Text>
                  <If when={bundle().status === "candidate"}>
                    <Btn
                      variant="primary"
                      disabled={s.labBusy()}
                      onPress={() => void s.promoteBundle(bundle().id)}
                      testID={"lab-promote-" + bundle().id}
                    >
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.publish")}</Text>
                    </Btn>
                  </If>
                </View>
                <Text class="text-[11px] text-faint truncate">
                  {t("evolution.publishActivates", { target: bundle().target_id, rev: bundle().revision })}
                  {activeRevision(bundle().target_id) !== undefined
                    ? t("evolution.activeRev", { rev: activeRevision(bundle().target_id)! })
                    : t("evolution.noActiveRevision")}
                  {" · manifest "}
                  {bundle().manifest_hash.slice(0, 12)}
                  {bundle().candidate_id ? t("evolution.candidateLabel", { id: String(bundle().candidate_id).slice(0, 8) }) : ""}
                </Text>
              </SwitchView></EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>{t("evolution.activeRollbackTab")}</Text>
          <If when={s.labActive().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">{t("evolution.noActiveBundles")}</Text>
          </If>
          <Each of={s.labActive()} key={(p) => p.target_kind + ":" + p.target_id}>
            {(ptr, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><SwitchView identity={ptr().active_revision} preset={DETAIL_IN} class="flex-row items-center gap-2 rounded-[10px] border border-accent bg-accent-weak px-3.5 py-2.5">
                <Chip label={t("status.active")} tone="success" />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {t("evolution.rollbackVersionInfo", { target: ptr().target_id, rev: ptr().active_revision, prev: ptr().previous_revision ?? t("lab.originalForgeLabel") })}
                </Text>
                <Btn
                  variant="pill"
                  disabled={s.labBusy() || ptr().active_revision === 0}
                  onPress={() => void s.rollbackBundle(ptr().target_id)}
                  testID={"lab-rollback-" + ptr().target_id}
                >
                  <Text class="text-[12px]">{t("action.rollback")}</Text>
                </Btn>
              </SwitchView></EntryView>
            )}
          </Each>
        </View>
      </View>
    </SettingsPage>
  );
}
