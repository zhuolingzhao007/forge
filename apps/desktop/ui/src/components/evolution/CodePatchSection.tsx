import { Disclosure } from "../../ui/Disclosure";
import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import type { EvolutionState } from "../../state/evolution";
import type { EvolutionProposal } from "../../types";
import { bestComparisonForProposal } from "../../lib/evolutionLevels";
import { Btn, Chip } from "../../ui/primitives";

const DEFAULT_CODE_OVERRIDE = "人工审阅源码 diff、沙箱编译日志与对照评测结果后确认激活";

function isSensitive(path: string): boolean {
  const lower = path.toLowerCase();
  return ["guard", "approval", "sandbox", "auth", "secret", "token", "policy", "mcp.rs", "forge-tools/src/lib.rs"].some((k) =>
    lower.includes(k),
  );
}

export function CodePatchSection(props: { state: EvolutionState; proposal: () => EvolutionProposal }) {
  const s = props.state;
  const openDiffPath = signal<string | null>(null);
  const showBuildLog = signal(false);
  const confirming = signal(false);
  const overrideReason = signal(DEFAULT_CODE_OVERRIDE);

  const pid = () => props.proposal().id;
  const patch = (): Record<string, unknown> =>
    ((props.proposal().proposed_change?.code_patch || {}) as Record<string, unknown>);

  const files = (): Array<{ path: string; content?: string }> => {
    const f = patch().files;
    return Array.isArray(f) ? (f as Array<{ path: string; content?: string }>) : [];
  };

  const diffs = (): Array<{ path: string; addedLines: number; removedLines: number; diff: string; isNew?: boolean }> => {
    const d = patch().diffs;
    return Array.isArray(d) ? (d as Array<{ path: string; addedLines: number; removedLines: number; diff: string; isNew?: boolean }>) : [];
  };

  const lastBuild = (): Record<string, unknown> | null => {
    const b = patch().last_build;
    return b && typeof b === "object" ? (b as Record<string, unknown>) : null;
  };

  const buildOk = () => lastBuild()?.success === true;
  const uiBuild = (): Record<string, unknown> | null => {
    const b = patch().desktop_ui_build;
    return b && typeof b === "object" ? (b as Record<string, unknown>) : null;
  };
  const uiBuildOk = () => uiBuild()?.success === true;
  const uiBundleKb = (): number => {
    const arts = uiBuild()?.artifacts;
    if (!Array.isArray(arts)) return 0;
    const nshc = arts.find(
      (a) => a && typeof a === "object" && (a as Record<string, unknown>).name === "bundle.nshc",
    ) as Record<string, unknown> | undefined;
    return Math.max(1, Math.round(Number(nshc?.bytes || 0) / 1024));
  };
  const uiHotUpdate = (): Record<string, unknown> | null => {
    const u = patch().desktop_ui_hot_update;
    return u && typeof u === "object" ? (u as Record<string, unknown>) : null;
  };
  const uiRollback = (): Record<string, unknown> | null => {
    const u = patch().desktop_ui_rollback;
    return u && typeof u === "object" ? (u as Record<string, unknown>) : null;
  };
  const isPromoted = () => props.proposal().status === "promoted";
  const isClosed = () => props.proposal().status === "rejected" || props.proposal().status === "rolled_back";

  const runningJob = () =>
    Object.values(s.evolutionJobs()).find(
      (j) => j.proposalId === pid() && j.status === "running" && String(j.kind).startsWith("code_"),
    ) || null;

  const comparison = () => bestComparisonForProposal(pid(), s.experiments(), s.experimentSamples());

  return (
    <View class="flex-col gap-2 rounded-[8px] border border-border bg-surface px-2.5 py-2.5" testID={"code-patch-section-" + pid()}>
      <View class="flex-row items-center gap-2 flex-wrap">
        <Chip label={`${files().length} 个源码文件`} tone="warning" />
        <Text class="text-[11.5px] text-foreground flex-1" style={{ fontWeight: 600 }}>
          {String(patch().summary || props.proposal().hypothesis || "")}
        </Text>
      </View>

      {/* File list and diffs */}
      <Each of={files()} key={(f) => f.path}>
        {(f) => {
          const path = f().path;
          const d = () => diffs().find((x) => x.path === path);
          return (
            <View class="flex-col gap-1 rounded-[6px] border border-border bg-surface-2 px-2 py-1.5">
              <View class="flex-row items-center gap-2">
                <Text class="font-mono text-[11px] text-foreground flex-1 truncate">{path}</Text>
                <If when={isSensitive(path)}>
                  <Chip label="安全敏感" tone="warning" />
                </If>
                <If when={d() !== undefined}>
                  <Text class="text-[10.5px] text-success">+{d()!.addedLines}</Text>
                  <Text class="text-[10.5px] text-danger">−{d()!.removedLines}</Text>
                  <Btn
                    variant="pill"
                    style={{ height: 22 }}
                    onPress={() => openDiffPath.set(openDiffPath() === path ? null : path)}
                    testID={"code-diff-toggle-" + pid() + "-" + path.replace(/\//g, "-")}
                  >
                    <Text class="text-[10.5px]">{openDiffPath() === path ? "收起 diff" : "看 diff"}</Text>
                  </Btn>
                </If>
              </View>
              <If when={openDiffPath() === path && d() !== undefined}>
                <EntryView preset={DETAIL_IN} class="rounded-[6px] bg-surface px-2 py-1.5 border border-border" style={{ maxHeight: 320 }}>
                  <Text class="font-mono text-[10.5px] text-foreground" style={{ lineHeight: 15 }}>
                    {d()!.diff.slice(0, 16_000)}
                  </Text>
                </EntryView>
              </If>
            </View>
          );
        }}
      </Each>

      {/* Build evidence */}
      <SwitchView identity={String(lastBuild()?.success ?? "none") + ":" + String(uiBuild()?.success ?? "none")} preset={DETAIL_IN} class="flex-col gap-1 rounded-[6px] border border-border bg-surface-2 px-2 py-1.5" testID={"code-build-box-" + pid()}>
        <View class="flex-row items-center gap-2">
          <Text class="text-[11px] text-muted-foreground">沙箱构建</Text>
          <If
            when={lastBuild() !== null}
            else={<Chip label="未构建" tone="default" />}
          >
            <Chip
              label={buildOk() ? "Seatbelt 沙箱编译通过" : "沙箱编译失败"}
              tone={buildOk() ? "success" : "warning"}
            />
            <Text class="text-[10.5px] text-faint">
              exit={String(lastBuild()!.exit_code ?? "-")} · {Math.round(Number(lastBuild()!.duration_ms || 0) / 1000)}s
            </Text>
          </If>
          <View class="flex-1" />
          <If when={lastBuild() !== null}>
            <Btn variant="pill" style={{ height: 22 }} onPress={() => showBuildLog.set(!showBuildLog())} testID={"code-build-log-btn-" + pid()}>
              <Text class="text-[10.5px]">{showBuildLog() ? "收起日志" : "构建日志"}</Text>
            </Btn>
          </If>
        </View>
        <Disclosure open={lastBuild() !== null && showBuildLog()} content={<Text class="font-mono text-[10px] text-muted-foreground" style={{ lineHeight: 14 }}>
            {String(lastBuild()?.stderr_tail || lastBuild()?.stdout_tail || "(无日志摘要)").slice(0, 4000)}
          </Text>} />
        <View class="flex-row items-center gap-2" testID={"code-ui-build-row-" + pid()}>
          <Text class="text-[11px] text-muted-foreground">桌面 UI</Text>
          <If
            when={uiBuild() !== null}
            else={<Chip label="未构建" tone="default" />}
          >
            <Chip
              label={uiBuildOk() ? "nsh build 通过" : "桌面 UI 构建失败"}
              tone={uiBuildOk() ? "success" : "warning"}
            />
            <Text class="text-[10.5px] text-faint">
              exit={String(uiBuild()!.exit_code ?? "-")} · {Math.round(Number(uiBuild()!.duration_ms || 0) / 1000)}s
              {uiBuildOk() ? " · bundle.nshc " + uiBundleKb() + " KB" : ""}
            </Text>
          </If>
        </View>
      </SwitchView>

      {/* Evaluation evidence */}
      <View class="flex-col gap-1 rounded-[6px] border border-border bg-surface-2 px-2 py-1.5" testID={"code-eval-box-" + pid()}>
        <Text class="text-[11px] text-muted-foreground" style={{ fontWeight: 600 }}>
          真实对照评测（baseline vs candidate）
        </Text>
        <If
          when={comparison() !== null}
          else={
            <Text class="text-[11px] text-faint">尚无对照样本。点击下方「隔离构建并评测」自动编译并跑真实对照实验。</Text>
          }
        >
          <Text class="text-[11px] text-foreground" style={{ lineHeight: 16 }}>
            基线（原版）：通过率 {Math.round(comparison()!.baseline.passRate * 100)}%（{comparison()!.baseline.passed}/
            {comparison()!.baseline.runs}）· 平均 {comparison()!.baseline.avgDurationMs}ms
          </Text>
          <Text class="text-[11px] text-foreground" style={{ lineHeight: 16 }}>
            候选（补丁版）：通过率 {Math.round(comparison()!.candidate.passRate * 100)}%（{comparison()!.candidate.passed}/
            {comparison()!.candidate.runs}）· 平均 {comparison()!.candidate.avgDurationMs}ms · 实验状态 {comparison()!.status}
          </Text>
        </If>
      </View>

      <If when={runningJob() !== null}>
        <View class="flex-col gap-0.5 rounded-[6px] border border-primary bg-surface-2 px-2 py-1.5">
          <Text class="text-[11px] text-accent">{runningJob()!.stage}</Text>
          <Each of={runningJob()!.progressLog.slice(-2)} key="index">
            {(line) => <Text class="font-mono text-[10px] text-muted-foreground">{line()}</Text>}
          </Each>
        </View>
      </If>

      {/* Action row */}
      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Btn
          variant="primary"
          disabled={runningJob() !== null}
          onPress={() => void s.startCodeBuildEval(pid())}
          testID={"code-build-eval-" + pid()}
        >
          <Text class="text-[11.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
            隔离构建并评测
          </Text>
        </Btn>
        <Btn
          variant="pill"
          disabled={runningJob() !== null}
          onPress={() => void s.startCodeAgentReplay(pid())}
          testID={"code-agent-replay-" + pid()}
        >
          <Text class="text-[11px]">真实编程回放（耗 token）</Text>
        </Btn>
        <If when={!isPromoted() && !isClosed()}>
          <Btn
            variant="pill"
            disabled={s.evolutionBusy()}
            onPress={() => void s.rejectProposal(pid())}
            testID={"reject-" + pid()}
          >
            <Text class="text-[11px]">拒绝</Text>
          </Btn>
        </If>
      </View>

      {/* Promotion / activation controls */}
      <If when={isPromoted()}>
        <View class="flex-row items-center gap-2 flex-wrap rounded-[6px] bg-surface-2 px-2 py-1.5 border border-border">
          <Chip
            label={"已激活 bundle rev " + String(patch().active_bundle_revision || patch().bundle_revision || "")}
            tone="success"
          />
          <Text class="text-[10.5px] text-muted-foreground flex-1">已切换运行时包，桌面源文件更新由开发宿主重新加载</Text>
          <If when={uiHotUpdate() !== null}>
            <Chip
              label={"已热更新桌面 UI · " + String((uiHotUpdate()!.files as string[] | undefined)?.length || 0) + " 文件"}
              tone="accent"
            />
          </If>
          <Btn variant="pill" onPress={() => void s.rollbackCodeBundle(pid())} testID={"code-rollback-btn-" + pid()}>
            <Text class="text-[11px]">一键回滚</Text>
          </Btn>
        </View>
      </If>
      <If when={isPromoted() && uiHotUpdate() !== null}>
        <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 15 }}>
          桌面 UI 源文件已写入 apps/desktop/ui（旧文件已备份）；nsh run 开发服务器会自动重建并热重载界面（TSX 原地热更新；ext/ui-native Rust 改动会自动重建宿主并重启应用）。
        </Text>
      </If>
      <If when={uiRollback() !== null}>
        <View class="flex-row items-center gap-2 flex-wrap rounded-[6px] bg-surface-2 px-2 py-1.5 border border-border">
          <Chip label="桌面 UI 已回滚" tone="default" />
          <Text class="text-[10.5px] text-muted-foreground flex-1">
            已还原 {String((uiRollback()!.restored as string[] | undefined)?.length || 0)} 个文件，移除{" "}
            {String((uiRollback()!.removed as string[] | undefined)?.length || 0)} 个新增文件
          </Text>
        </View>
      </If>

      <If when={!isPromoted() && !isClosed()}>
        <View class="flex-col gap-1.5 rounded-[6px] border border-border bg-surface-2 px-2 py-1.5">
          <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 15 }}>
            人工审阅后激活（promote_bundle）：必须已通过沙箱构建；若尚未评测或评测有回归，需保留非空跳过理由才会允许强制激活。
          </Text>
          <Input
            class="h-[28px] w-full"
            value={overrideReason()}
            placeholder="激活/跳过理由（记录到审计）"
            testID={"code-override-input-" + pid()}
            onChange={(e) => overrideReason.set(e.value)}
          />
          <If
            when={confirming()}
            else={
              <View class="flex-row justify-end">
                <Btn
                  variant="primary"
                  disabled={!buildOk()}
                  onPress={() => confirming.set(true)}
                  testID={"code-promote-btn-" + pid()}
                >
                  <Text class="text-[11.5px] text-primary-foreground">审阅后激活 bundle…</Text>
                </Btn>
              </View>
            }
          >
            <EntryView preset={CARD_IN} class="flex-row items-center justify-end gap-2">
              <Btn variant="pill" onPress={() => confirming.set(false)}>
                <Text class="text-[11px]">取消</Text>
              </Btn>
              <Btn
                variant="primary"
                disabled={overrideReason().trim() === ""}
                onPress={() => {
                  confirming.set(false);
                  void s.promoteCodeBundle(pid(), overrideReason().trim());
                }}
                testID={"code-promote-confirm-" + pid()}
              >
                <Text class="text-[11.5px] text-primary-foreground" style={{ fontWeight: 600 }}>
                  确认立即激活（切 bundle 指针）
                </Text>
              </Btn>
            </EntryView>
          </If>
        </View>
      </If>
    </View>
  );
}
