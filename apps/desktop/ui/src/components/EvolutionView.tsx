import { effect, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { relativeTime } from "../ui/format";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Btn, Chip, inputClass } from "../ui/primitives";

export function EvolutionView(props: { state: AppState }) {
  const s = props.state;
  const approver = signal("local-user");
  effect(() => {
    if (s.nav() === "evolution") void s.loadEvolution();
  });
  const canPromote = (status: string) => status === "eligible" || status === "awaiting_approval";
  return (
    <PageView>
      <PageHeader title="进化中心" sub={`${s.proposals().length} 个候选 · ${s.activeRevisions().length} 个激活指针`}>
        <View style={{ flex: 1 }} />
        <View style={{ width: 150 }}>
          <Input
            value={approver()}
            onChange={(e) => approver.set(e.value)}
            placeholder="审批人"
            accessibilityLabel="审批人"
            testID="evolution-approver"
            class={inputClass}
            style={{ height: 30 }}
          />
        </View>
        <Btn variant="pill" disabled={s.evolutionBusy()} onPress={() => void s.scanOpportunities()} testID="evolution-scan">
          <Icon name="refresh-cw" size={13} />
          <Text class="text-[12px]">扫描机会</Text>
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
          <Each of={s.opportunities()} key={(o) => o.id}>
            {(opp) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={opp().category} tone="accent" />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">{opp().observation_kind}</Text>
                <Text class="text-[11.5px] text-muted-foreground">
                  ×{opp().occurrence_count} · {opp().distinct_runs} 次运行 · 置信 {Math.round(opp().confidence * 100)}%
                </Text>
                <Chip label={opp().status} />
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>候选提案 (Proposals)</Text>
          <If when={s.proposals().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有候选。用 `forge evolution propose-agent` 创建非激活的 Agent 修订候选。</Text>
          </If>
          <Each of={s.proposals()} key={(p) => p.id}>
            {(proposal) => (
              <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3">
                <View class="flex-row items-center gap-2">
                  <Chip
                    label={proposal().status}
                    tone={
                      proposal().status === "promoted"
                        ? "success"
                        : proposal().status === "rejected"
                          ? "danger"
                          : proposal().status === "eligible" || proposal().status === "awaiting_approval"
                            ? "accent"
                            : "default"
                    }
                  />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {proposal().target_kind}:{proposal().target_id || "-"}
                  </Text>
                  <Text class="text-[11px] text-faint">
                    rev {proposal().baseline_revision ?? "-"} → {proposal().candidate_revision ?? "-"}
                  </Text>
                  <View style={{ flex: 1 }} />
                  <Text class="text-[11px] text-faint">{relativeTime(proposal().updated_at)}</Text>
                </View>
                <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>{proposal().hypothesis}</Text>
                <View class="flex-row items-center gap-2">
                  <Text class="text-[11px] text-faint flex-1 truncate">id {proposal().id}</Text>
                  <If when={canPromote(proposal().status)}>
                    <Btn
                      variant="primary"
                      disabled={s.evolutionBusy() || approver().trim() === ""}
                      onPress={() => void s.promoteProposal(proposal().id, approver())}
                      testID={"promote-" + proposal().id}
                    >
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>通过并提升</Text>
                    </Btn>
                    <Btn variant="danger" disabled={s.evolutionBusy()} onPress={() => void s.rejectProposal(proposal().id)}>
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>拒绝</Text>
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
                <Chip label={exp().status} tone={exp().status === "evaluated" ? "success" : "default"} />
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
                <Chip label={ptr().target_kind} tone="accent" />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {ptr().target_id} · active rev {ptr().active_revision} (prev {ptr().previous_revision ?? "-"}) · gen {ptr().generation}
                </Text>
                <Btn
                  variant="pill"
                  disabled={s.evolutionBusy() || ptr().previous_revision === null || ptr().previous_revision === undefined || approver().trim() === ""}
                  onPress={() => void s.rollbackTarget(ptr().target_kind, ptr().target_id, approver())}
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
                <Chip label={promo().decision} tone={promo().decision === "promoted" ? "success" : "warning"} />
                <Text class="text-[12px] text-foreground flex-1 truncate">
                  {promo().target_kind}:{promo().target_id} {promo().old_revision ?? "-"} → {promo().new_revision ?? "-"} · {promo().approved_by || "-"}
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
