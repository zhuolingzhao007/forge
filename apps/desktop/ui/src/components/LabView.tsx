import { EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { Text, View } from "nsh";
import { Icon } from "ui-native";
import type { StoreCore } from "../state/core";
import type { LabState } from "../state/lab";
import { relativeTime } from "../ui/format";
import { Btn, Chip } from "../ui/primitives";
import { InlineNotice, SettingsPage } from "./settings/parts";

const STATUS_LABELS: Record<string, string> = {
  created: "已建候选",
  materialized: "已落盘",
  built: "已构建",
  failed: "构建失败",
  evaluated: "已评估",
  promoted: "已发布",
  rejected: "已拒绝",
  candidate: "待发布",
  active: "激活中",
  retired: "已退役",
};

const statusLabel = (status: string) => STATUS_LABELS[status] || status;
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
      title="实验发布"
      description={`${s.labCandidates().length} 个候选 · ${s.labBundles().length} 个运行时包`}
    >
      <InlineNotice message={() => s.notice()} />
      <View testID="lab-content-motion" class="flex-col gap-3.5">
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn variant="primary" disabled={s.labBusy()} onPress={() => void s.createLabCandidate()} testID="lab-create">
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>从最新快照建候选</Text>
          </Btn>
          <Btn variant="pill" disabled={s.labBusy()} onPress={() => void s.loadLab()} testID="lab-refresh">
            <Icon name="refresh-cw" size={13} />
            <Text class="text-[12px]">刷新</Text>
          </Btn>
        </View>
        <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 18 }}>
          实验室进化的是 Forge 自身的产物：快照 → 隔离候选 → 构建 → 运行时包 → 发布。
          配置与知识（Agent / 团队 / 经验 / Skill）的进化在进化中心。
        </Text>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>候选 (Candidates)</Text>
          <If when={s.labCandidates().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              还没有候选。点「从最新快照建候选」从 Forge 的项目快照派生隔离层。
            </Text>
          </If>
          <Each of={s.labCandidates()} key={(c) => c.id}>
            {(candidate, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><SwitchView identity={candidate().status} preset={DETAIL_IN} class="flex-col gap-1 rounded-[10px] border border-border bg-surface px-3.5 py-2.5">
                <View class="flex-row items-center gap-2">
                  <Chip label={statusLabel(candidate().status)} tone={statusTone(candidate().status)} />
                  <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 550 }}>{candidate().id.slice(0, 8)}</Text>
                  <Text class="text-[11.5px] text-muted-foreground flex-1 truncate">
                    基于快照 {candidate().base_snapshot_id.slice(0, 8)}
                    {candidate().layer_id ? ` · 隔离层 ${String(candidate().layer_id).slice(0, 8)}` : ""}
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
                    <Text class="text-[12px]">构建并打包</Text>
                  </Btn>
                </If>
                <If when={candidate().manifest?.build?.exit_code !== undefined}>
                  <Text class="text-[11px] text-faint">
                    构建 exit {String(candidate().manifest?.build?.exit_code)}
                    {candidate().manifest?.build?.sandboxed ? " · 沙箱内" : " · 无沙箱"}
                  </Text>
                </If>
              </SwitchView></EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>运行时包 (Runtime Bundles)</Text>
          <If when={s.labBundles().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">
              还没有运行时包。选择桌面候选并点击「构建并打包」，完成后可在这里发布。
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
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>发布</Text>
                    </Btn>
                  </If>
                </View>
                <Text class="text-[11px] text-faint truncate">
                  发布后 {bundle().target_id} 激活 rev {bundle().revision}
                  {activeRevision(bundle().target_id) !== undefined
                    ? ` · 当前激活 rev ${activeRevision(bundle().target_id)}`
                    : " · 当前无激活版本"}
                  {" · manifest "}
                  {bundle().manifest_hash.slice(0, 12)}
                  {bundle().candidate_id ? ` · 候选 ${String(bundle().candidate_id).slice(0, 8)}` : ""}
                </Text>
              </SwitchView></EntryView>
            )}
          </Each>
        </View>

        <View class="flex-col gap-2">
          <Text class="text-faint uppercase tracking-[0.05em]" style={{ fontSize: 11, fontWeight: 650 }}>激活与回滚 (Active)</Text>
          <If when={s.labActive().length === 0}>
            <Text class="text-[12.5px] text-muted-foreground">还没有激活的运行时包。</Text>
          </If>
          <Each of={s.labActive()} key={(p) => p.target_kind + ":" + p.target_id}>
            {(ptr, index) => (
              <EntryView preset={CARD_IN} delay={Math.min(index(), 5) * 25} class="flex-col"><SwitchView identity={ptr().active_revision} preset={DETAIL_IN} class="flex-row items-center gap-2 rounded-[10px] border border-accent bg-accent-weak px-3.5 py-2.5">
                <Chip label="激活中" tone="success" />
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {ptr().target_id} · rev {ptr().active_revision} · 可回滚到{" "}
                  {ptr().previous_revision ?? "原版 Forge"}
                </Text>
                <Btn
                  variant="pill"
                  disabled={s.labBusy() || ptr().active_revision === 0}
                  onPress={() => void s.rollbackBundle(ptr().target_id)}
                  testID={"lab-rollback-" + ptr().target_id}
                >
                  <Text class="text-[12px]">回滚</Text>
                </Btn>
              </SwitchView></EntryView>
            )}
          </Each>
        </View>
      </View>
    </SettingsPage>
  );
}
