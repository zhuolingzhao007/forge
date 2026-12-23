import { Text, View, signal } from "nsh";
import type { InputRef } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { MissionAttempt, MissionDetail, MissionInboxItem, MissionTask } from "../../types";
import { gateNameLabel, inboxKindLabel, pipelineLabel, relativeTime, stageKindLabel, statusLabel, statusTone } from "../../ui/format";
import { PageScroll } from "../../ui/page";
import { Btn, Chip } from "../../ui/primitives";
import { Composer } from "../Composer";
import { ApprovalCard } from "../chat/ApprovalCard";
import { TraceList } from "../task/TraceList";

function inboxSummary(item: MissionInboxItem): string {
  const payload = (item.payload || {}) as Record<string, unknown>;
  const proposal = payload.proposal as Record<string, unknown> | undefined;
  const reason = (typeof payload.reason === "string" && payload.reason) || (proposal && typeof proposal.reason === "string" ? proposal.reason : "");
  if (typeof payload.tool === "string") {
    const path = typeof payload.path === "string" && payload.path ? ` ${payload.path}` : "";
    const summary = typeof payload.summary === "string" && payload.summary ? ` — ${payload.summary}` : "";
    return `${inboxKindLabel(item.kind)}：${payload.tool}${path}${summary}`;
  }
  const rawName = typeof payload.name === "string" ? payload.name : "";
  const gateName = rawName ? gateNameLabel(rawName) : (typeof payload.gateId === "string" ? payload.gateId : "");
  const detail = reason || gateName;
  return detail ? `${inboxKindLabel(item.kind)}：${detail}` : inboxKindLabel(item.kind);
}

export function MissionDetailView(props: { s: AppState; mission: MissionDetail }) {
  const s = props.s;
  const m = () => props.mission;
  const status = () => m().status;
  const tab = signal("overview");
  const steerDraft = signal("");
  const messageDraft = signal("");
  const messageInputRef = signal<InputRef | undefined>(undefined);
  const sendMessage = () => {
    const text = messageDraft().trim();
    if (!text) return;
    messageDraft.set("");
    void s.sendMissionMessage(text);
  };
  const tabs: [string, string][] = [["overview", "概览"], ["output", "实时输出"], ["graph", "任务图"], ["timeline", "时间线"], ["cost", "成本"]];
  const summary = () => {
    const x = m();
    const done = x.tasks.filter((t) => t.status === "merged").length;
    const active = x.stages.find((st) => st.status === "running" || st.status === "gating");
    const stageName = active ? stageKindLabel(active.kind) : "";
    const openInbox = x.inbox.filter((i) => i.status === "open");
    if (x.status === "draft") return "草稿：点击「启动执行」，规划 Agent 会阅读项目并拆分任务";
    if (x.status === "running") {
      if (openInbox.length > 0) {
        return `需要你处理 ${openInbox.length} 项：${openInbox.map((i) => inboxKindLabel(i.kind)).join("、")}`;
      }
      const tasksPart = x.tasks.length > 0 ? ` · 任务 ${done}/${x.tasks.length} 完成` : "";
      return `执行中${stageName ? " · " + stageName + "阶段" : ""}${tasksPart}`;
    }
    if (x.status === "paused") return `已暂停${x.pauseReason ? "（" + x.pauseReason + "）" : ""}`;
    if (x.status === "completed") return `已完成 · ${x.tasks.length} 个任务全部合并`;
    if (x.status === "failed") return "执行失败，请查看下方失败分诊与时间线";
    if (x.status === "cancelled") return "已取消";
    return x.status;
  };
  return (
    <View class="flex-col flex-1" style={{ minHeight: 0 }}>
    <PageScroll gap={12}>
      <View class="flex-row flex-wrap items-center gap-2">
        <If when={status() === "draft"}>
          <Btn variant="primary" onPress={() => void s.startMission()} testID="mission-start">
            <Icon name="play" size={11} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>启动执行</Text>
          </Btn>
        </If>
        <If when={status() === "running"}>
          <Btn variant="pill" onPress={() => void s.pauseMission()} testID="mission-pause">
            <Icon name="square" size={11} />
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>暂停</Text>
          </Btn>
        </If>
        <If when={status() === "paused" || status() === "cancelled"}>
          <Btn variant="primary" onPress={() => void s.resumeMission()} testID="mission-resume">
            <Icon name="play" size={11} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>继续</Text>
          </Btn>
        </If>
        <If when={status() === "running" || status() === "paused"}>
          <Btn variant="danger" onPress={() => void s.cancelMission()} testID="mission-cancel">
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>取消任务</Text>
          </Btn>
        </If>
        <If when={status() === "completed" || status() === "failed" || status() === "cancelled"}>
          <Btn variant="pill" onPress={() => void s.archiveMission()} testID="mission-archive">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>归档</Text>
          </Btn>
        </If>
        <Btn variant="pill" onPress={() => void s.forkMission()} testID="mission-fork">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>分叉</Text>
        </Btn>
        <If when={!!m().parentId}>
          <Btn variant="pill" onPress={() => void s.adoptFork(m().id)} testID="mission-adopt-fork">
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>采纳回父任务</Text>
          </Btn>
        </If>
        <Btn variant="pill" onPress={() => void s.refreshActiveMission()} testID="mission-refresh">
          <Icon name="refresh-cw" size={11} />
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>刷新</Text>
        </Btn>
      </View>

      <View class="flex-row items-center gap-2 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
        <Chip label={statusLabel(status())} tone={statusTone(status())} />
        <Text class="text-[12.5px] text-foreground flex-1" style={{ fontWeight: 550 }}>{summary()}</Text>
        <Text class="text-[11px] text-faint">计划 v{m().planVersion || 0}</Text>
      </View>

      <View class="flex-row items-center gap-1.5">
        <Each of={tabs} key={(t) => t[0]}>
          {(t) => (
            <Btn variant="pill" active={tab() === t()[0]} onPress={() => tab.set(t()[0])} testID={"mission-tab-" + t()[0]}>
              <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{t()[1]}</Text>
            </Btn>
          )}
        </Each>
      </View>

      <If when={tab() === "overview"}>
        <If when={s.missionTrace().length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>实时输出</Text>
            <TraceList items={() => s.missionTrace()} limit={30} maxHeight={200} showAttempt={false} />
          </View>
        </If>

        <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface p-3">
          <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>目标</Text>
          <Text class="text-[13px] text-foreground" style={{ lineHeight: 21 }}>{m().objective}</Text>
          <If when={!!m().pauseReason}>
            <Text class="text-[11.5px] text-warning">暂停原因：{m().pauseReason || ""}</Text>
          </If>
          <If when={(m().messages || []).length > 0}>
            <View class="flex-col gap-1 pt-1">
              <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>对话指令</Text>
              <Each of={(m().messages || []).slice(-6)} key={(msg, index) => String(index)}>
                {(msg) => <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>· {msg().text}</Text>}
              </Each>
            </View>
          </If>
        </View>

        <View class="flex-col gap-1.5">
          <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>阶段（{pipelineLabel(m().pipeline)}）</Text>
          <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
            <Each of={m().stages} key={(st) => st.id}>
              {(st, index) => (
                <View class="flex-row items-center gap-2 px-3 py-2.5 border-b border-border">
                  <Text class="text-[11px] text-faint" style={{ width: 18 }}>{String(index() + 1)}</Text>
                  <Text class="text-[12.5px] text-foreground flex-1" style={{ fontWeight: 550 }}>{stageKindLabel(st().kind)}</Text>
                  <Chip label={statusLabel(st().status)} tone={statusTone(st().status)} />
                  <If when={st().status === "passed"}>
                    <Btn variant="pill" onPress={() => void s.rollbackMission(st().id)} testID={"mission-rollback-" + st().id}>
                      <Text class="text-[11px] text-muted-foreground">回滚到此阶段</Text>
                    </Btn>
                  </If>
                </View>
              )}
            </Each>
          </View>
        </View>

        <If when={m().tasks.length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>任务（{m().tasks.length}）</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().tasks} key={(t) => t.id}>
                {(t) => (
                  <View class="flex-col gap-1 px-3 py-2.5 border-b border-border">
                    <View class="flex-row items-center gap-2">
                      <Text class="font-mono text-[11px] text-muted-foreground">{t().id}</Text>
                      <Text class="text-[12.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>{t().card.objective}</Text>
                      <Chip label={statusLabel(t().status)} tone={statusTone(t().status)} />
                    </View>
                    <View class="flex-row flex-wrap items-center gap-1.5">
                      <Text class="text-[11px] text-faint">{t().card.profile} · V{t().verifyLevel} · {t().attempts} 次尝试</Text>
                      <If when={t().card.dependsOn.length > 0}>
                        <Text class="text-[11px] text-muted-foreground">依赖 {t().card.dependsOn.join(", ")}</Text>
                      </If>
                      <Text class="font-mono text-[10.5px] text-muted-foreground">{t().card.writeScope.join(", ")}</Text>
                    </View>
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>

        <If when={m().attempts.length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>执行尝试（{m().attempts.length}）</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().attempts} key={(a) => a.id}>
                {(a) => (
                  <View class="flex-col gap-1.5 px-3 py-2 border-b border-border">
                    <View class="flex-row items-center gap-2">
                      <Text class="font-mono text-[11px] text-muted-foreground">{a().id}</Text>
                      <Text class="text-[11.5px] text-muted-foreground flex-1">{a().profile} · {a().taskId || ""}</Text>
                      <If when={a().tokens > 0}>
                        <Text class="text-[11px] text-faint">{a().tokens} tokens</Text>
                      </If>
                      <Chip label={statusLabel(a().status)} tone={statusTone(a().status)} />
                    </View>
                    <If when={a().status === "running" || a().status === "queued" || a().status === "takeover"}>
                      <View class="flex-row items-center gap-1.5">
                        <View class="flex-1 rounded-[7px] border border-border-strong bg-surface px-2">
                          <Input
                            value={steerDraft()}
                            onChange={(e) => steerDraft.set(e.value)}
                            placeholder="Steer 指令 / 交还摘要…"
                            accessibilityLabel={"Steer " + a().id}
                            testID={"steer-input-" + a().id}
                            style={{ height: 28, fontSize: 11.5 }}
                          />
                        </View>
                        <If when={a().status === "running" || a().status === "queued"}>
                          <Btn variant="pill" onPress={() => void s.steerAttempt(a().id, steerDraft())} testID={"steer-send-" + a().id}>
                            <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>Steer</Text>
                          </Btn>
                          <Btn variant="pill" onPress={() => void s.takeoverAttempt(a().id)} testID={"takeover-" + a().id}>
                            <Text class="text-[11px] text-foreground" style={{ fontWeight: 550 }}>接管</Text>
                          </Btn>
                        </If>
                        <If when={a().status === "takeover"}>
                          <Btn variant="primary" onPress={() => void s.handbackAttempt(a().id, steerDraft())} testID={"handback-" + a().id}>
                            <Text class="text-[11px] text-primary-foreground" style={{ fontWeight: 550 }}>交还</Text>
                          </Btn>
                        </If>
                      </View>
                    </If>
                    <If when={(a().steered || []).length > 0}>
                      <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 16 }}>指令：{(a().steered || []).join(" · ")}</Text>
                    </If>
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>

        <If when={m().gates.length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>门禁</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().gates} key={(g) => g.id}>
                {(g) => (
                  <View class="flex-row items-center gap-2 px-3 py-2.5 border-b border-border">
                    <Text class="text-[12.5px] text-foreground flex-1">{gateNameLabel(g().name)}</Text>
                    <Chip label={g().kind} />
                    <Chip label={statusLabel(g().status)} tone={statusTone(g().status)} />
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>

        <If when={m().inbox.length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>待处理</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().inbox} key={(i) => i.id}>
                {(i) => {
                  const p = () => (i().payload || {}) as Record<string, unknown>;
                  const actionable = () => i().status === "open" && !!(p().gateId || p().proposalId || i().kind === "tool_approval");
                  return (
                    <View class="flex-col">
                      <If when={actionable()}>
                        <ApprovalCard
                          pending={() => ({ id: i().id, tool: i().kind, summary: inboxSummary(i()), path: "" })}
                          heading="需要你确认"
                          chipLabel="待处理"
                          allowLabel="通过"
                          denyLabel="拒绝"
                          hideRemember={true}
                          allowTestID={"inbox-pass-" + i().id}
                          denyTestID={"inbox-fail-" + i().id}
                          onDecide={(id, allow) => void s.answerInbox(id, allow ? "pass" : "fail")}
                        />
                      </If>
                      <If when={!actionable()}>
                        <View class="flex-row items-center gap-2 px-3 py-2.5 border-b border-border">
                          <Text class="text-[12.5px] text-foreground flex-1">{inboxSummary(i())}</Text>
                          <Chip label={i().status === "open" ? "待处理" : "已处理"} tone={i().status === "open" ? "warning" : undefined} />
                        </View>
                      </If>
                    </View>
                  );
                }}
              </Each>
            </View>
          </View>
        </If>

        <If when={(m().blackboard || []).length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>黑板</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().blackboard || []} key={(b) => b.id}>
                {(b) => (
                  <View class="flex-col gap-1 px-3 py-2.5 border-b border-border">
                    <View class="flex-row items-center gap-2">
                      <Chip label={b().kind} />
                      <Text class="font-mono text-[12px] text-foreground flex-1">{b().key}</Text>
                      <Text class="text-[11px] text-muted-foreground">v{b().version}</Text>
                      <Chip label={b().status === "active" ? "生效" : "已失效"} tone={b().status === "active" ? "success" : undefined} />
                    </View>
                    <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 16 }}>{JSON.stringify(b().value).slice(0, 180)}</Text>
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>

        <If when={(m().planProposals || []).length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>计划变更</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().planProposals || []} key={(p) => p.id}>
                {(p) => (
                  <View class="flex-row items-center gap-2 px-3 py-2.5 border-b border-border">
                    <Text class="font-mono text-[11px] text-muted-foreground">{p().id}</Text>
                    <Text class="text-[12px] text-foreground flex-1">{p().proposal.kind} · {p().proposal.reason}</Text>
                    <Chip label={statusLabel(p().status)} tone={statusTone(p().status)} />
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>

        <If when={(m().triage || []).length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>失败分诊</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().triage || []} key={(t) => t.id}>
                {(t) => (
                  <View class="flex-col gap-0.5 px-3 py-2.5 border-b border-border">
                    <View class="flex-row items-center gap-2">
                      <Text class="font-mono text-[11px] text-muted-foreground">{t().taskId || "-"}</Text>
                      <Chip label={t().category} />
                      <Text class="text-[11.5px] text-foreground flex-1">{t().action}</Text>
                      <Text class="text-[10.5px] text-faint">{Math.round(t().confidence * 100)}%</Text>
                    </View>
                    <If when={!!t().repro}>
                      <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 16 }}>{t().repro}</Text>
                    </If>
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>
        <If when={!!m().forkVariant}>
          <Text class="text-[11.5px] text-muted-foreground">分叉变体：{m().forkVariant}（父任务 {m().parentId}）</Text>
        </If>
        <If when={(m().findings || []).length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>发现项（{(m().findings || []).length}）</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().findings || []} key={(f) => f.id}>
                {(f) => (
                  <View class="flex-col gap-1 px-3 py-2.5 border-b border-border">
                    <View class="flex-row items-center gap-2">
                      <Chip label={f().severity} tone={f().severity === "blocker" ? "danger" : "warning"} />
                      <Text class="text-[12px] text-foreground flex-1">{f().message}</Text>
                      <Text class="text-[10.5px] text-faint">{f().source} · {f().category}</Text>
                    </View>
                    <If when={!!f().evidence}>
                      <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ lineHeight: 16 }}>{f().evidence}</Text>
                    </If>
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>
        <If when={(m().regressionTests || []).length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>红队回归（{(m().regressionTests || []).length}）</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().regressionTests || []} key={(r) => r.id}>
                {(r) => (
                  <View class="flex-row items-center gap-2 px-3 py-2.5 border-b border-border">
                    <Text class="font-mono text-[11px] text-muted-foreground">{r().id}</Text>
                    <Text class="text-[12px] text-foreground flex-1">{r().kind} · {r().attackId || ""}</Text>
                    <Text class="text-[10.5px] text-faint">{r().taskId || ""}</Text>
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>
        <If when={(m().tournaments || []).length > 0}>
          <View class="flex-col gap-1.5">
            <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>竞赛（{(m().tournaments || []).length}）</Text>
            <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
              <Each of={m().tournaments || []} key={(tr) => tr.id}>
                {(tr) => (
                  <View class="flex-row items-center gap-2 px-3 py-2.5 border-b border-border">
                    <Text class="font-mono text-[11px] text-muted-foreground">{tr().id}</Text>
                    <Text class="text-[12px] text-foreground flex-1">{tr().taskId} · {tr().variants.map((v) => v.label).join(" / ")}</Text>
                    <Text class="text-[10.5px] text-faint">{tr().winnerAttemptId ? "胜 " + tr().winnerAttemptId : ""}</Text>
                    <Chip label={statusLabel(tr().status)} tone={statusTone(tr().status)} />
                  </View>
                )}
              </Each>
            </View>
          </View>
        </If>
      </If>

      <If when={tab() === "output"}>
        <If when={s.missionTrace().length === 0}>
          <Text class="text-[12px] text-muted-foreground">暂无输出；规划或执行开始后这里会实时显示工具调用与模型输出。</Text>
        </If>
        <TraceList items={() => s.missionTrace()} limit={300} maxHeight={520} />
      </If>

      <If when={tab() === "graph"}>
        <If when={m().tasks.length === 0}>
          <Text class="text-[12px] text-muted-foreground">暂无任务；计划阶段提交任务后会显示依赖关系。</Text>
        </If>
        <Each of={m().tasks} key={(t) => t.id}>
          {(t) => (
            <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
              <View class="flex-row items-center gap-2">
                <Text class="font-mono text-[11px] text-muted-foreground">{t().id}</Text>
                <Text class="text-[12.5px] text-foreground flex-1" style={{ fontWeight: 550 }}>{t().card.objective}</Text>
                <Chip label={statusLabel(t().status)} tone={statusTone(t().status)} />
              </View>
              <Text class="text-[11px] text-muted-foreground">
                {t().card.dependsOn.length > 0 ? "依赖 ← " + t().card.dependsOn.join(", ") : "无依赖（可并行）"}
              </Text>
              <Text class="text-[11px] text-muted-foreground">{t().card.profile} · V{t().verifyLevel} · 尝试 {t().attempts}</Text>
              <Text class="font-mono text-[10.5px] text-muted-foreground">{t().card.writeScope.join(", ")}</Text>
            </View>
          )}
        </Each>
      </If>

      <If when={tab() === "timeline"}>
        <If when={s.missionEvents().length === 0}>
          <Text class="text-[12px] text-muted-foreground">暂无事件</Text>
        </If>
        <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
          <Each of={s.missionEvents()} key={(e) => String(e.seq)}>
            {(e) => (
              <View class="flex-col gap-0.5 px-3 py-2 border-b border-border">
                <View class="flex-row items-center gap-2">
                  <Text class="font-mono text-[11px] text-faint" style={{ width: 34 }}>#{e().seq}</Text>
                  <Text class="font-mono text-[11.5px] text-foreground flex-1">{e().type}</Text>
                  <Text class="text-[10.5px] text-faint">{e().actor} · {relativeTime(e().ts)}</Text>
                </View>
                <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 16 }}>{JSON.stringify(e().payload).slice(0, 180)}</Text>
              </View>
            )}
          </Each>
        </View>
      </If>

      <If when={tab() === "cost"}>
        <View class="flex-row flex-wrap items-center gap-2 rounded-[10px] border border-border bg-surface px-3 py-2">
          <Text class="text-[11px] text-faint uppercase tracking-[0.05em]" style={{ fontWeight: 600 }}>预算</Text>
          <Text class="text-[11.5px] text-muted-foreground">
            已用 {((m().budgetLedger as { spentCostUsd: number }).spentCostUsd).toFixed(2)} · 预留 {((m().budgetLedger as { reservedCostUsd: number }).reservedCostUsd).toFixed(2)} · {(m().budgetLedger as { spentTokens: number }).spentTokens} tokens
          </Text>
          <Text class="text-[11px] text-faint">
            上限 {(m().budgetLedger as { maxTokens?: number | null }).maxTokens ?? "—"} tokens / {(m().budgetLedger as { maxCostUsd?: number | null }).maxCostUsd ?? "—"}
          </Text>
        </View>
        <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
          <Each of={m().attempts} key={(a) => a.id}>
            {(a) => (
              <View class="flex-row items-center gap-2 px-3 py-2 border-b border-border">
                <Text class="font-mono text-[11px] text-muted-foreground flex-1">{a().id}</Text>
                <Text class="text-[11px] text-muted-foreground">{a().tokens} tokens · {a().cost.toFixed(2)}</Text>
                <Chip label={statusLabel(a().status)} tone={statusTone(a().status)} />
              </View>
            )}
          </Each>
        </View>
      </If>

      <Text class="text-[11px] text-faint">任务 ID：{m().id} · 计划 v{m().planVersion || 0} · 事件 {m().eventCount} 条 · 更新于 {relativeTime(m().updatedAt)}</Text>
    </PageScroll>
          <Composer
            s={s}
            draft={messageDraft}
            inputRef={messageInputRef}
            placeholder="继续对话 / 补充要求… 取消或完成后可发送消息自动继续；输入 @ 引用文件或符号"
            submitLabel="发送指令"
            submitIcon="send"
            busy={() => false}
            onSend={sendMessage}
            model={s.model}
            onModelChange={s.setModel}
            agent={s.agent}
            onAgentChange={s.setAgent}
            thinking={s.thinkingLevel}
            onThinkingChange={s.setThinkingLevel}
            policy={s.approvalPolicy}
            onPolicyChange={(v) => void s.setApprovalPolicy(v)}
            locked={() => false}
            attachments={{
              list: s.attachments,
              remove: s.removeAttachment,
              pickFiles: s.pickFiles,
              pickImages: s.pickImages,
              pasteClipboard: s.pasteClipboard,
              handlePaste: s.handlePaste,
            }}
            idPrefix="mission-msg-"
          />
    </View>
  );
}
