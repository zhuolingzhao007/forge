import { computed, effect, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { relativeTime } from "../ui/format";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Btn, Chip, inputClass } from "../ui/primitives";
import type { EvolutionOpportunity } from "../types";

const KIND_LABELS: Record<string, string> = {
  repeated_command: "重复命令",
  repeated_file_read: "重复读取文件",
  repeated_diagnostic: "重复诊断",
  repeated_probe: "重复探测",
  excessive_context: "上下文过大",
  context_overflow: "上下文溢出",
  missing_knowledge: "缺少知识",
  missing_tool: "缺少工具",
  missing_capability: "缺少能力",
  build_contention: "构建争抢",
  long_critical_path: "关键路径过长",
  user_correction: "用户纠正",
  regression: "引入回归",
};

const STATUS_LABELS: Record<string, string> = {
  open: "待处理",
  accepted: "已采纳",
  promoted: "已提升",
  rejected: "已拒绝",
  candidate: "候选",
  proposed: "已提议",
  eligible: "可提升",
  awaiting_approval: "待审批",
  planning: "规划中",
  planned: "待运行",
  running: "运行中",
  experimenting: "实验中",
  evaluated: "已评估",
  inconclusive: "结论不明",
};

const kindLabel = (kind: string) => KIND_LABELS[kind] || kind;
const statusLabel = (status: string) => STATUS_LABELS[status] || status;
const statusTone = (status: string) =>
  status === "promoted" || status === "evaluated" || status === "accepted"
    ? "success"
    : status === "rejected" || status === "inconclusive"
      ? "danger"
      : status === "eligible" || status === "awaiting_approval"
        ? "accent"
        : "default";

type KindGroup = {
  kind: string;
  groups: number;
  occurrences: number;
  runs: number;
  confidence: number;
  status: string;
};

export function EvolutionView(props: { state: AppState }) {
  const s = props.state;
  effect(() => {
    if (s.nav() === "evolution") void s.loadEvolution();
  });
  const canPromote = (status: string) => status === "eligible" || status === "awaiting_approval";
  // The autonomous cycle works per observation kind, so the list answers the
  // same question: how much of each kind is open, and how strong is it.
  const kindGroups = computed<KindGroup[]>(() => {
    const groups = new Map<string, KindGroup>();
    for (const opp of s.opportunities() as EvolutionOpportunity[]) {
      const entry = groups.get(opp.observation_kind) || {
        kind: opp.observation_kind,
        groups: 0,
        occurrences: 0,
        runs: 0,
        confidence: 0,
        status: opp.status,
      };
      entry.groups += 1;
      entry.occurrences += opp.occurrence_count;
      entry.runs = Math.max(entry.runs, opp.distinct_runs);
      entry.confidence = Math.max(entry.confidence, opp.confidence);
      if (opp.status === "open") entry.status = "open";
      groups.set(opp.observation_kind, entry);
    }
    return Array.from(groups.values()).sort(
      (a, b) => b.occurrences * b.confidence - a.occurrences * a.confidence,
    );
  });
  return (
    <PageView>
      <PageHeader title="进化中心" sub={`${s.proposals().length} 个候选 · ${s.activeRevisions().length} 个激活指针`}>
        <View style={{ flex: 1 }} />
        <Btn variant="pill" disabled={s.evolutionBusy()} onPress={() => void s.scanOpportunities()} testID="evolution-scan">
          <Icon name="refresh-cw" size={13} />
          <Text class="text-[12px]">扫描机会</Text>
        </Btn>
        <Btn variant="primary" disabled={s.evolutionBusy()} onPress={() => void s.autoEvolve()} testID="evolution-auto">
          <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>自动进化</Text>
        </Btn>
        <Btn variant="pill" onPress={() => void s.loadEvolution()} testID="evolution-refresh">
          <Text class="text-[12px]">刷新</Text>
        </Btn>
      </PageHeader>
      <PageScroll maxWidth={920} gap={14}>
        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>改进机会 (Opportunities)</Text>
          <If when={s.opportunities().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有改进机会。完成运行后会自动分析观测；也可以点击「扫描机会」重新分析历史运行。</Text>
          </If>
          <Each of={kindGroups()} key={(g) => g.kind}>
            {(group) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{kindLabel(group().kind)}</Text>
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                  {group().groups} 组 · 累计 {group().occurrences} 次 · {group().runs} 次运行 · 置信 {Math.round(group().confidence * 100)}%
                </Text>
                <Chip label={statusLabel(group().status)} tone={statusTone(group().status)} />
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>候选提案 (Proposals)</Text>
          <If when={s.proposals().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有候选。点「自动进化」会把重复出现的浪费提炼成待审批经验；Agent/Team/Skill 候选则用 `forge evolution propose-*` 创建。</Text>
          </If>
          <Each of={s.proposals()} key={(p) => p.id}>
            {(proposal) => (
              <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
                <View class="flex-row items-center gap-2">
                  <Chip label={statusLabel(proposal().status)} tone={statusTone(proposal().status)} />
                  <Chip label={proposal().target_kind} tone="accent" />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {proposal().proposed_change?.title || proposal().target_id || "-"}
                  </Text>
                  <Text class="text-[11px] text-faint">
                    rev {proposal().baseline_revision ?? "-"} → {proposal().candidate_revision ?? "-"}
                  </Text>
                  <View style={{ flex: 1 }} />
                  <Text class="text-[11px] text-faint">{relativeTime(proposal().updated_at)}</Text>
                </View>
                <If when={!!proposal().proposed_change?.rule}>
                  <Text class="text-[12.5px] text-foreground" style={{ lineHeight: 19 }}>{proposal().proposed_change?.rule}</Text>
                </If>
                <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>{proposal().hypothesis}</Text>
                <View class="flex-row items-center gap-2">
                  <Text class="text-[11px] text-faint flex-1 truncate">id {proposal().id}</Text>
                  <If when={canPromote(proposal().status)}>
                    <Btn
                      variant="primary"
                      disabled={s.evolutionBusy()}
                      onPress={() => void s.promoteProposal(proposal().id)}
                      testID={"promote-" + proposal().id}
                    >
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>通过</Text>
                    </Btn>
                    <Btn variant="pill" disabled={s.evolutionBusy()} onPress={() => void s.rejectProposal(proposal().id)}>
                      <Text class="text-[12px]">拒绝</Text>
                    </Btn>
                  </If>
                </View>
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>实验 (Experiments)</Text>
          <If when={s.experiments().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有实验记录。</Text>
          </If>
          <Each of={s.experiments()} key={(e) => e.id}>
            {(exp) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={statusLabel(exp().status)} tone={statusTone(exp().status)} />
                <Text class="text-[12px] text-foreground">{exp().id.slice(0, 8)}</Text>
                <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">proposal {exp().proposal_id.slice(0, 8)}</Text>
                <Text class="text-[11px] text-faint">{relativeTime(exp().updated_at)}</Text>
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>激活版本与回滚 (Active Revisions)</Text>
          <If when={s.activeRevisions().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">没有激活版本指针。</Text>
          </If>
          <Each of={s.activeRevisions()} key={(p) => p.target_kind + ":" + p.target_id + ":" + p.scope_kind + ":" + p.scope_id}>
            {(ptr) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={kindLabel(ptr().target_kind)} tone="accent" />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {ptr().target_id.slice(0, 8)} · 当前 rev {ptr().active_revision} (上一版 {ptr().previous_revision ?? "-"}) · gen {ptr().generation}
                </Text>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy() || ptr().previous_revision === null || ptr().previous_revision === undefined}
                  onPress={() => void s.rollbackTarget(ptr().target_kind, ptr().target_id)}
                  testID={"rollback-" + ptr().target_id}
                >
                  <Text class="text-[12px]">回滚</Text>
                </Btn>
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>晋升记录 (Promotions)</Text>
          <If when={s.promotions().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">暂无晋升记录。</Text>
          </If>
          <Each of={s.promotions()} key={(p) => p.id}>
            {(promo) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={promo().decision === "promoted" ? "已提升" : "已回滚"} tone={promo().decision === "promoted" ? "success" : "warning"} />
                <Text class="text-[12px] text-foreground flex-1 truncate">
                  {kindLabel(promo().target_kind)} · {promo().target_id.slice(0, 8)} {promo().old_revision ?? "-"} → {promo().new_revision ?? "-"} · {promo().approved_by || "-"}
                </Text>
                <Text class="text-[11px] text-faint">{relativeTime(promo().created_at)}</Text>
              </View>
            )}
          </Each>
        </View>
      </PageScroll>
    </PageView>
  );
}
