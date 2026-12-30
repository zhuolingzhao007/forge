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
  "project" | "projects" | "notice" | "settings" | "settingsSection" | "saveSettings" | "rollbackBundle"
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
      title="进化中心"
      description={`${openOpportunities()} 条待处理机会 · ${pendingProposals()} 个待验证候选 · ${s.activeRevisions().length} 个激活指针`}
    >
      <InlineNotice message={() => s.notice()} />
      <SwitchView identity={s.evolutionViewScope()} preset={DETAIL_IN} testID="evolution-scope-motion" class="flex-col gap-3.5">
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Text class="text-[11.5px] text-muted-foreground">进化作用域</Text>
          <Btn
            variant="pill"
            active={s.evolutionViewScope() === "project" && !!s.project()}
            disabled={!s.project()}
            onPress={() => s.setEvolutionViewScope("project")}
            testID="evolution-view-scope-project"
          >
            <Text class="text-[11.5px]">{s.project() ? `当前项目（${s.project()!.name}）` : "当前项目（未选择）"}</Text>
          </Btn>
          <Btn
            variant="pill"
            active={s.evolutionViewScope() === "all" || !s.project()}
            onPress={() => s.setEvolutionViewScope("all")}
            testID="evolution-view-scope-all"
          >
            <Text class="text-[11.5px]">全部项目</Text>
          </Btn>
          <Text class="text-[11px] text-faint flex-1">
            {s.evolutionViewScope() === "project" && s.project()
              ? "扫描/提炼针对本项目；列表展示本项目 + 全局项（不混入其他项目提案）。经验、技能、流程、预算、Agent 默认仅本项目生效。"
              : "跨项目汇总全部观测与提案。采纳时仍可在每张提案卡上选择「仅本项目」或「全局」。"}
          </Text>
        </View>
      <View class="flex-row gap-2.5">
        <View class="flex-1 flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>① 自动记忆飞轮（后台持续运行）</Text>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            每次对话结束自动复盘经验、按成败与浪费复发调置信度，并按提问相关性注入后续对话——无需在这里审批。也可在「项目记忆」里直接固定或停用经验。
          </Text>
          <View class="flex-row">
            <Btn variant="pill" onPress={() => s.settingsSection.set("memory")} testID="evolution-goto-memory">
              <Text class="text-[11.5px] text-foreground">查看项目记忆</Text>
            </Btn>
          </View>
        </View>
        <View class="flex-1 flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3 py-2.5">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>② 配置与代码提案（当前页 · 人工采纳）</Text>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            运行结束自动采集真实信号并生成提案 → 在此看清「采纳后改什么、在哪里生效」后审阅采纳（或跑对照评测）→ 下一次运行生效，下方跟踪实际注入次数与效果，可一键回滚。
          </Text>
          <View class="flex-row items-center gap-2">
            <Switch
              checked={s.settings().autoEvolve !== false}
              onChange={(v) => void s.saveSettings({ autoEvolve: v })}
              label="运行后自动提炼提案"
              testID="evolution-auto-draft-enabled"
            />
            <Text class="text-[11px] text-muted-foreground">运行后自动提炼提案（模型起草）</Text>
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
          <Text class="text-[11.5px]">{s.evolutionUseModel() ? "模型提炼：开" : "模型提炼：关"}</Text>
        </Btn>
        <Btn
          variant="pill"
          disabled={s.evolutionBusy()}
          onPress={() => void s.scanOpportunities()}
          testID="evolution-scan"
        >
          <Icon name="refresh-cw" size={13} />
          <Text class="text-[12px]">扫描机会</Text>
        </Btn>
        <Btn
          variant="primary"
          disabled={s.evolutionBusy()}
          onPress={() => void s.autoEvolve()}
          testID="evolution-auto"
        >
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
            {s.evolutionBusy() ? "提炼中…" : "提炼待审提案"}
          </Text>
        </Btn>
      </View>
        <InsightsPanel state={s} />
        <View class="flex-row gap-2">
          <KpiCard
            label="待处理机会"
            value={() => String(openOpportunities())}
            hint={() => `共 ${s.opportunities().length} 条 · ${kindGroups().length} 类`}
          />
          <KpiCard
            label="预计可省"
            value={() => formatMs(avoidedMsTotal())}
            hint={() => "按观测估算的避免耗时"}
          />
          <KpiCard
            label="待验证候选"
            value={() => String(pendingProposals())}
            hint={() => `已晋升 ${s.proposals().filter((p) => p.status === "promoted").length} 个`}
          />
          <KpiCard
            label="晋升效果"
            value={() => `${effectSummary().improved}/${effectSummary().total}`}
            hint={() =>
              effectSummary().regressed > 0
                ? `${effectSummary().regressed} 项变差，建议回滚`
                : "改善数 / 有记录晋升数"
            }
          />
        </View>

        <LevelOverview state={s} />
        <CodeBootstrapPanel state={s} />
        <ProposalList state={s} />
        <EffectivenessList state={s} />

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            改进机会 (Opportunities)
          </Text>
          <If when={s.opportunities().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              还没有改进机会。完成运行后会自动分析观测；也可以点击「扫描机会」重新分析历史运行。
            </Text>
          </If>
          <Each of={kindGroups()} key={(g) => g.kind}>
            {(group, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                  {kindLabel(group().kind)}
                </Text>
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                  {group().groups} 组 · 累计 {group().occurrences} 次 · {group().runs} 次运行 · 置信{" "}
                  {Math.round(group().confidence * 100)}%
                  {group().avoidedMs > 0 ? ` · 预计可省 ${formatMs(group().avoidedMs)}` : ""}
                </Text>
                <Chip label={statusLabel(group().status)} tone={statusTone(group().status)} />
              </EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            生效中的版本与回滚 (Active Revisions)
          </Text>
          <If when={s.activeRevisions().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">没有生效中的版本指针。</Text>
          </If>
          <Each
            of={s.activeRevisions()}
            key={(p) => p.target_kind + ":" + p.target_id + ":" + p.scope_kind + ":" + p.scope_id}
          >
            {(ptr, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={targetLabel(ptr().target_kind)} tone="accent" />
                <Text class="text-[12px] text-foreground flex-1 truncate">
                  {pointerTitle(ptr().target_kind, ptr().target_id)} · 当前 rev {ptr().active_revision}（上一版{" "}
                  {ptr().previous_revision ?? "-"}）· 第 {ptr().generation} 代 ·{" "}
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
                  <Text class="text-[12px]">回滚</Text>
                </Btn>
              </EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>
            晋升记录 (Promotions)
          </Text>
          <If when={s.promotions().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">暂无晋升记录。</Text>
          </If>
          <Each of={s.promotions()} key={(p) => p.id}>
            {(promo, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip
                  label={promo().decision === "promoted" ? "已晋升" : "已回滚"}
                  tone={promo().decision === "promoted" ? "success" : "warning"}
                />
                <Text class="text-[12px] text-foreground flex-1 truncate">
                  {targetLabel(promo().target_kind)} ·{" "}
                  {pointerTitle(promo().target_kind, promo().target_id)} ·{" "}
                  {promo().old_revision ?? "-"} → {promo().new_revision ?? "-"} ·{" "}
                  {promo().approved_by || "-"}
                  {promo().evidence_json?.samples ? ` · 实验样本 ${promo().evidence_json?.samples}` : ""}
                  {promo().rolled_back_at ? " · 已回滚" : ""}
                </Text>
                <If when={!!promo().override_reason}>
                  <Chip label="跳过验证" tone="warning" />
                </If>
                <Text class="text-[11px] text-faint">{relativeTime(promo().created_at)}</Text>
              </EntryView>
            )}
          </Each>
        </View>
      </SwitchView>
    </SettingsPage>
  );
}
