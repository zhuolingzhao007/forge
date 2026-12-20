import { effect, signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../store";
import { relativeTime } from "../ui/format";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Btn, Chip, inputClass } from "../ui/primitives";

export function LabView(props: { state: AppState }) {
  const s = props.state;
  const approver = signal("local-user");
  effect(() => {
    if (s.nav() === "lab") void s.loadLab();
  });
  return (
    <PageView>
      <PageHeader title="实验室" sub={`${s.labCandidates().length} 个候选 · ${s.labBundles().length} 个运行时包`}>
        <View style={{ flex: 1 }} />
        <View style={{ width: 150 }}>
          <Input
            value={approver()}
            onChange={(e) => approver.set(e.value)}
            placeholder="审批人"
            accessibilityLabel="审批人"
            testID="lab-approver"
            class={inputClass}
            style={{ height: 30 }}
          />
        </View>
        <Btn variant="pill" onPress={() => void s.loadLab()} testID="lab-refresh">
          <Icon name="refresh-cw" size={13} />
          <Text class="text-[12px]">刷新</Text>
        </Btn>
      </PageHeader>
      <PageScroll maxWidth={920} gap={14}>
        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>待改进项 (Improvements)</Text>
          <If when={s.labOpportunities().length === 0 && s.labProposals().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有改进机会或提案。</Text>
          </If>
          <Each of={s.labOpportunities().slice(0, 5)} key={(o) => o.id}>
            {(opp) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label="opportunity" tone="accent" />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">{opp().observation_kind}</Text>
                <Text class="text-[11.5px] text-muted-foreground">×{opp().occurrence_count} · {Math.round(opp().confidence * 100)}%</Text>
              </View>
            )}
          </Each>
          <Each of={s.labProposals().slice(0, 5)} key={(p) => p.id}>
            {(proposal) => (
              <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <Chip label={proposal().status} />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {proposal().target_kind}:{proposal().target_id || "-"} · {proposal().hypothesis}
                </Text>
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>候选构建 (Candidates)</Text>
          <If when={s.labCandidates().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              还没有候选。使用 `forge lab candidate create --snapshot ID` 从快照派生隔离层并构建。
            </Text>
          </If>
          <Each of={s.labCandidates()} key={(c) => c.id}>
            {(candidate) => (
              <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <View class="flex-row items-center gap-2">
                  <Chip
                    label={candidate().status}
                    tone={candidate().status === "built" || candidate().status === "promoted" ? "success" : candidate().status === "failed" ? "danger" : "default"}
                  />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{candidate().id.slice(0, 8)}</Text>
                  <Text class="text-[11px] text-faint flex-1 truncate">
                    base {candidate().base_snapshot_id.slice(0, 8)} · {candidate().slot_path}
                  </Text>
                  <Text class="text-[11px] text-faint">{relativeTime(candidate().updated_at)}</Text>
                </View>
                <If when={!!candidate().manifest?.build}>
                  <Text class="text-[11.5px] text-muted-foreground truncate">
                    build exit {candidate().manifest.build.exit_code ?? "?"} · {candidate().manifest.build.duration_ms ?? 0}ms · {candidate().manifest.binary_rel || ""}
                  </Text>
                </If>
              </View>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>运行时发布 (Releases)</Text>
          <If when={s.labActive().length > 0}>
            <Each of={s.labActive()} key={(p) => p.target_kind + ":" + p.target_id}>
              {(ptr) => (
                <View class="flex-row items-center gap-2 rounded-[10px] border border-accent bg-accent-weak px-3.5 py-2.5">
                  <Chip label="active" tone="success" />
                  <Text class="text-[12.5px] text-foreground flex-1 truncate">
                    {ptr().target_id} · 当前激活 revision {ptr().active_revision} · 可回滚到 {ptr().previous_revision ?? "-"}
                  </Text>
                  <Btn
                    variant="pill"
                    disabled={s.labBusy() || ptr().previous_revision === null || ptr().previous_revision === undefined || approver().trim() === ""}
                    onPress={() => void s.rollbackBundle(ptr().target_id, approver())}
                    testID={"lab-rollback-" + ptr().target_id}
                  >
                    <Text class="text-[12px]">回滚</Text>
                  </Btn>
                </View>
              )}
            </Each>
          </If>
          <If when={s.labBundles().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              还没有运行时包。候选构建成功后运行 `forge lab bundle create`，然后在此审批发布。
            </Text>
          </If>
          <Each of={s.labBundles()} key={(b) => b.id}>
            {(bundle) => (
              <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <View class="flex-row items-center gap-2">
                  <Chip
                    label={bundle().status}
                    tone={bundle().status === "active" ? "success" : bundle().status === "retired" ? "default" : "warning"}
                  />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>
                    {bundle().target_id}#{bundle().revision} · {bundle().version}
                  </Text>
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">{bundle().label}</Text>
                  <If when={bundle().status === "candidate"}>
                    <Btn
                      variant="primary"
                      disabled={s.labBusy() || approver().trim() === ""}
                      onPress={() => void s.promoteBundle(bundle().id, approver())}
                      testID={"lab-promote-" + bundle().id}
                    >
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>批准发布</Text>
                    </Btn>
                  </If>
                </View>
                <Text class="text-[11px] text-faint truncate">
                  manifest {bundle().manifest_hash.slice(0, 16)} · candidate {bundle().candidate_id?.slice(0, 8) || "-"} · {relativeTime(bundle().updated_at)}
                </Text>
              </View>
            )}
          </Each>
        </View>
      </PageScroll>
    </PageView>
  );
}
