import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { computed, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { EvolutionState } from "../state/evolution";
import type { AppState } from "../store";
import { relativeTime } from "../ui/format";
import { Btn, Chip, Switch } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";
import { EffectivenessList } from "./evolution/EffectivenessList";
import { LevelOverview } from "./evolution/LevelOverview";
import { CodeBootstrapPanel } from "./evolution/CodeBootstrapPanel";
import { ProposalList } from "./evolution/ProposalList";
import { InsightsPanel } from "./evolution/InsightsPanel";
import {
  formatMs,
  kindLabel,
  statusLabel,
  statusTone,
  targetLabel,
} from "./evolution/labels";
import type { EvolutionOpportunity } from "../types";
import { pointerScopeLabel } from "../lib/evolutionScope";
import { t } from "../i18n";

type KindGroup = {
  kind: string;
  groups: number;
  occurrences: number;
  runs: number;
  confidence: number;
  avoidedMs: number;
  status: string;
};

function KpiCard(props: { label: string; value: () => string; hint?: () => string }) {
  return (
    <EntryView preset={CARD_IN} class="flex-col gap-0.5 rounded-[10px] border border-border bg-surface px-3 py-2" style={{ flex: 1 }}>
      <Text class="text-[10.5px] text-faint uppercase tracking-[0.05em]">{props.label}</Text>
      <Text class="text-[18px] text-foreground" style={{ fontWeight: 650 }}>{props.value()}</Text>
      <If when={!!props.hint}>
        <Text class="text-[11px] text-muted-foreground truncate">{props.hint ? props.hint() : ""}</Text>
      </If>
    </EntryView>
  );
}

type EvolutionViewState = EvolutionState & Pick<AppState,
  "project" | "projects" | "notice" | "settings" | "settingsSection" | "selectSettingsSection" | "saveSettings" | "rollbackBundle"
>;

export function EvolutionView(props: { state: EvolutionViewState }) {
  const s = props.state;

  const kindGroups = computed<KindGroup[]>(() => {
    const groups = new Map<string, KindGroup>();
    for (const opp of s.opportunities() as EvolutionOpportunity[]) {
      const avoided = Number(opp.estimated_benefit?.avoided_ms || 0);
      const entry = groups.get(opp.observation_kind) || {
        kind: opp.observation_kind,
        groups: 0,
        occurrences: 0,
        runs: 0,
        confidence: 0,
        avoidedMs: 0,
        status: opp.status,
      };
      entry.groups += 1;
      entry.occurrences += opp.occurrence_count;
      entry.runs = Math.max(entry.runs, opp.distinct_runs);
      entry.confidence = Math.max(entry.confidence, opp.confidence);
      entry.avoidedMs += avoided;
      if (opp.status === "open") entry.status = "open";
      groups.set(opp.observation_kind, entry);
    }
    return Array.from(groups.values()).sort(
      (a, b) => b.occurrences * b.confidence - a.occurrences * a.confidence,
    );
  });

  const openOpportunities = computed(() => s.opportunities().filter((o) => o.status === "open").length);
  const avoidedMsTotal = computed(() =>
    s.opportunities().reduce((sum, o) => sum + Number(o.estimated_benefit?.avoided_ms || 0), 0),
  );
  const pendingProposals = computed(
    () =>
      s.proposals().filter((p) =>
        ["proposed", "candidate", "experimenting", "eligible", "awaiting_approval"].includes(p.status),
      ).length,
  );
  const effectSummary = computed(() => {
    const rows = s.effectiveness();
    return {
      total: rows.length,
      improved: rows.filter((r) => r.verdict === "improved").length,
      regressed: rows.filter((r) => r.verdict === "regressed").length,
    };
  });
  const pointerTitle = (kind: string, id: string) =>
    s.effectiveness().find((r) => r.target_kind === kind && r.target_id === id)?.title || id.slice(0, 8);

  return (
    <SettingsPage
      title={t("evolution.centerTitle")}
      description={t("evolution.opportunitiesSummary", { open: openOpportunities(), pending: pendingProposals(), active: s.activeRevisions().length })}
    >
      <InlineNotice message={() => s.notice()} />
      <View class="flex-col gap-3.5">
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Text class="text-[11.5px] text-muted-foreground">{t("evolution.scopeLabel")}</Text>
          <Btn
            variant="pill"
            active={s.evolutionViewScope() === "project" && !!s.project()}
            disabled={!s.project()}
            onPress={() => s.setEvolutionViewScope("project")}
            testID="evolution-view-scope-project"
          >
            <Text class="text-[11.5px]">{s.project() ? t("project.currentLabel", { name: s.project()!.name }) : t("project.currentNoneSelected")}</Text>
          </Btn>
          <Btn
            variant="pill"
            active={s.evolutionViewScope() === "all" || !s.project()}
            onPress={() => s.setEvolutionViewScope("all")}
            testID="evolution-view-scope-all"
          >
            <Text class="text-[11.5px]">{t("project.allProjects")}</Text>
          </Btn>
          <Text class="text-[11px] text-faint flex-1">
            {s.evolutionViewScope() === "project" && s.project()
              ? t("knowledge.scopeNote")
              : t("evolution.crossProjectDesc")}
          </Text>
        </View>
      <SwitchView identity={s.evolutionViewScope()} preset={DETAIL_IN} testID="evolution-scope-motion" class="flex-col gap-3.5">
      <View class="flex-row gap-2.5">
        <View class="flex-1 flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("knowledge.memoryFlywheelTitle")}</Text>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {t("knowledge.autoExperienceDesc")}
          </Text>
          <View class="flex-row">
            <Btn variant="pill" onPress={() => s.selectSettingsSection("memory")} testID="evolution-goto-memory">
              <Text class="text-[11.5px] text-foreground">{t("knowledge.viewProjectMemory")}</Text>
            </Btn>
          </View>
        </View>
        <View class="flex-1 flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t("evolution.configProposalsStep")}</Text>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {t("evolution.loopOverviewDesc")}
          </Text>
          <View class="flex-row items-center gap-2">
            <Switch
              checked={s.settings().autoEvolve !== false}
              onChange={(v) => void s.saveSettings({ autoEvolve: v })}
              label={t("settings.autoDraftProposalsLabel")}
              testID="evolution-auto-draft-enabled"
            />
            <Text class="text-[11px] text-muted-foreground">{t("evolution.autoDraftDesc")}</Text>
          </View>
        </View>
      </View>
      <View class="flex-row items-center gap-2 flex-wrap">
        <Btn
          variant="pill"
          active={s.evolutionUseModel()}
          disabled={s.evolutionBusy()}
          onPress={() => s.setEvolutionUseModel(!s.evolutionUseModel())}
          testID="evolution-use-model"
        >
          <Text class="text-[11.5px]">{s.evolutionUseModel() ? t("skills.modelDraftingOn") : t("knowledge.modelDraftOff")}</Text>
        </Btn>
        <Btn
          variant="pill"
          disabled={s.evolutionBusy()}
          onPress={() => void s.scanOpportunities()}
          testID="evolution-scan"
        >
          <Icon name="refresh-cw" size={13} />
          <Text class="text-[12px]">{t("evolution.scanOpportunities")}</Text>
        </Btn>
        <Btn
          variant="primary"
          disabled={s.evolutionBusy()}
          onPress={() => void s.autoEvolve()}
          testID="evolution-auto"
        >
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
            {s.evolutionBusy() ? t("status.drafting") : t("evolution.draftProposals")}
          </Text>
        </Btn>
      </View>
        <InsightsPanel state={s} />
        <View class="flex-row gap-2">
          <KpiCard
            label={t("evolution.openOpportunities")}
            value={() => String(openOpportunities())}
            hint={() => t("common.totalKindsCount", { total: s.opportunities().length, kinds: kindGroups().length })}
          />
          <KpiCard
            label={t("common.estTimeSaved")}
            value={() => formatMs(avoidedMsTotal())}
            hint={() => t("evolution.estimatedTimeSaved")}
          />
          <KpiCard
            label={t("evolution.pendingCandidates")}
            value={() => String(pendingProposals())}
            hint={() => t("evolution.promotedCount", { n: s.proposals().filter((p) => p.status === "promoted").length })}
          />
          <KpiCard
            label={t("evolution.promotionImpact")}
            value={() => `${effectSummary().improved}/${effectSummary().total}`}
            hint={() =>
              effectSummary().regressed > 0
                ? t("evolution.regressionHint", { n: effectSummary().regressed })
                : t("evolution.improvedPromotions")
            }
          />
        </View>

        <LevelOverview state={s} />
        <CodeBootstrapPanel state={s} />
        <ProposalList state={s} />
        <EffectivenessList state={s} />

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            {t("evolution.improvementOpportunities")}
          </Text>
          <If when={s.opportunities().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              {t("evolution.emptyOpportunitiesHint")}
            </Text>
          </If>
          <Each of={kindGroups()} key={(g) => g.kind}>
            {(group, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                  {kindLabel(group().kind)}
                </Text>
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                  {t("evolution.candidateStats", { groups: group().groups, occ: group().occurrences, runs: group().runs, conf: Math.round(group().confidence * 100) })}
                  {group().avoidedMs > 0 ? t("evolution.estSavings", { time: formatMs(group().avoidedMs) }) : ""}
                </Text>
                <Chip label={statusLabel(group().status)} tone={statusTone(group().status)} />
              </EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            {t("evolution.activeRevisionsTitle")}
          </Text>
          <If when={s.activeRevisions().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">{t("lab.noActivePointers")}</Text>
          </If>
          <Each
            of={s.activeRevisions()}
            key={(p) => p.target_kind + ":" + p.target_id + ":" + p.scope_kind + ":" + p.scope_id}
          >
            {(ptr, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={targetLabel(ptr().target_kind)} tone="accent" />
                <Text class="text-[12px] text-foreground flex-1 truncate">
                  {pointerTitle(ptr().target_kind, ptr().target_id)} ·{" "}
                  {t("evolution.currentRevLabel", { cur: ptr().active_revision, prev: ptr().previous_revision ?? "-", gen: ptr().generation })} ·{" "}
                  {pointerScopeLabel(ptr().scope_kind, ptr().scope_id, s.project()?.id, s.projects())}
                </Text>
                <Btn
                  variant="pill"
                  disabled={
                    s.evolutionBusy() ||
                    ptr().active_revision === 0 ||
                    ((ptr().target_kind === "agent" || ptr().target_kind === "team") &&
                      (ptr().previous_revision === null || ptr().previous_revision === undefined))
                  }
                  onPress={() => {
                    if (ptr().target_kind === "runtime_bundle") {
                      void s.rollbackBundle(ptr().target_id);
                    } else {
                      void s.rollbackTarget(
                        ptr().target_kind,
                        ptr().target_id,
                        ptr().scope_kind === "project" ? "project" : "global",
                      );
                    }
                  }}
                  testID={"rollback-" + ptr().target_id}
                >
                  <Text class="text-[12px]">{t("action.rollback")}</Text>
                </Btn>
              </EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            {t("evolution.promotionsTitle")}
          </Text>
          <If when={s.promotions().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">{t("evolution.noPromotions")}</Text>
          </If>
          <Each of={s.promotions()} key={(p) => p.id}>
            {(promo, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip
                  label={promo().decision === "promoted" ? t("status.promoted") : t("status.rolledBack")}
                  tone={promo().decision === "promoted" ? "success" : "warning"}
                />
                <Text class="text-[12px] text-foreground flex-1 truncate">
                  {targetLabel(promo().target_kind)} ·{" "}
                  {pointerTitle(promo().target_kind, promo().target_id)} ·{" "}
                  {promo().old_revision ?? "-"} → {promo().new_revision ?? "-"} ·{" "}
                  {promo().approved_by || "-"}
                  {promo().evidence_json?.samples ? t("evolution.sampleCount", { n: String(promo().evidence_json?.samples) }) : ""}
                  {promo().rolled_back_at ? " · " + t("status.rolledBack") : ""}
                </Text>
                <If when={!!promo().override_reason}>
                  <Chip label={t("status.verificationSkipped")} tone="warning" />
                </If>
                <Text class="text-[11px] text-faint">{relativeTime(promo().created_at)}</Text>
              </EntryView>
            )}
          </Each>
        </View>
      </SwitchView>
      </View>
    </SettingsPage>
  );
}
