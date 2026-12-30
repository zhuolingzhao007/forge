import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import type { EvolutionState } from "../../state/evolution";
import type { EvolutionProposal } from "../../types";
import { bestComparisonForProposal } from "../../lib/evolutionLevels";
import { Btn, Chip } from "../../ui/primitives";

export function ReplayExperimentBox(props: { state: EvolutionState; proposal: () => EvolutionProposal }) {
  const s = props.state;
  const fixtureDir = signal("");
  const reps = signal(1);
  const pid = () => props.proposal().id;

  const runningJob = () =>
    Object.values(s.evolutionJobs()).find(
      (j) => j.proposalId === pid() && j.status === "running" && j.kind === "replay",
    ) || null;

  const comparison = () => bestComparisonForProposal(pid(), s.experiments(), s.experimentSamples());

  return (
    <View class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface px-2.5 py-2" testID={"replay-box-" + pid()}>
      <View class="flex-row items-center gap-2">
        <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 600 }}>
          真实回放对照实验（自动产样本）
        </Text>
        <Text class="text-[10.5px] text-faint flex-1 truncate">真实 Pi 会话 + 独立检查脚本，不手填数字</Text>
      </View>

      <If when={comparison() !== null}>
        <SwitchView identity={comparison()!.status} preset={DETAIL_IN} class="flex-row items-center gap-2 flex-wrap">
          <Chip label={"样本实验 " + comparison()!.status} tone={comparison()!.status === "evaluated" ? "success" : "accent"} />
          <Text class="text-[11px] text-foreground">
            基线 {comparison()!.baseline.passed}/{comparison()!.baseline.runs} 通过（{comparison()!.baseline.avgDurationMs}ms）
          </Text>
          <Text class="text-[11px] text-foreground">
            候选 {comparison()!.candidate.passed}/{comparison()!.candidate.runs} 通过（{comparison()!.candidate.avgDurationMs}ms）
          </Text>
        </SwitchView>
      </If>

      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Input
          class="h-[26px] flex-1 min-w-[180px]"
          value={fixtureDir()}
          placeholder={s.defaultReplayFixtureDir() ? "fixture 目录（默认 " + s.defaultReplayFixtureDir().split("/").pop() + "）" : "fixture 目录（留空用默认）"}
          testID={"replay-fixture-" + pid()}
          onChange={(e) => fixtureDir.set(e.value)}
        />
        <Btn variant="pill" active={reps() === 1} style={{ height: 26 }} onPress={() => reps.set(1)}>
          <Text class="text-[10.5px]">1 轮</Text>
        </Btn>
        <Btn variant="pill" active={reps() === 2} style={{ height: 26 }} onPress={() => reps.set(2)}>
          <Text class="text-[10.5px]">2 轮</Text>
        </Btn>
        <Btn
          variant="primary"
          disabled={runningJob() !== null || isClosedOrPromoted(props.proposal())}
          onPress={() =>
            void s.startReplayExperiment(
              pid(),
              fixtureDir().trim() || undefined,
              reps(),
            )
          }
          testID={"replay-run-" + pid()}
        >
          <Text class="text-[11px] text-primary-foreground" style={{ fontWeight: 550 }}>
            {runningJob() ? "回放执行中…" : "运行真实回放对照"}
          </Text>
        </Btn>
      </View>

      <If when={runningJob() !== null}>
        <SwitchView identity={runningJob()!.stage} preset={DETAIL_IN} class="flex-col gap-0.5 pt-0.5">
          <Text class="text-[10.5px] text-accent">{runningJob()!.stage}</Text>
          <Each of={runningJob()!.progressLog.slice(-2)} key="index">
            {(line) => <Text class="font-mono text-[10px] text-muted-foreground">{line()}</Text>}
          </Each>
        </SwitchView>
      </If>
    </View>
  );
}

function isClosedOrPromoted(p: EvolutionProposal): boolean {
  return p.status === "promoted" || p.status === "rejected" || p.status === "rolled_back";
}
