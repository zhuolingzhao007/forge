import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import type { EvolutionState } from "../../state/evolution";
import type { EvolutionProposal } from "../../types";
import { bestComparisonForProposal } from "../../lib/evolutionLevels";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";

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
          {t("evolution.realReplayExperimentTitle")}
        </Text>
        <Text class="text-[10.5px] text-faint flex-1 truncate">{t("lab.realPiSessionsDesc")}</Text>
      </View>

      <If when={comparison() !== null}>
        <SwitchView identity={comparison()!.status} preset={DETAIL_IN} class="flex-row items-center gap-2 flex-wrap">
          <Chip label={t("lab.sampleExperimentStatus", { status: comparison()!.status })} tone={comparison()!.status === "evaluated" ? "success" : "accent"} />
          <Text class="text-[11px] text-foreground">
            {t("verify.baselinePassed", { passed: comparison()!.baseline.passed, runs: comparison()!.baseline.runs, ms: comparison()!.baseline.avgDurationMs })}
          </Text>
          <Text class="text-[11px] text-foreground">
            {t("lab.candidatePassSummary", { passed: comparison()!.candidate.passed, runs: comparison()!.candidate.runs, ms: comparison()!.candidate.avgDurationMs })}
          </Text>
        </SwitchView>
      </If>

      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Input
          class="h-[26px] flex-1 min-w-[180px]"
          value={fixtureDir()}
          placeholder={s.defaultReplayFixtureDir() ? t("lab.fixtureDirLabelDefault", { name: s.defaultReplayFixtureDir().split("/").pop() || "" }) : t("lab.fixtureDirLabelDirectory")}
          testID={"replay-fixture-" + pid()}
          onChange={(e) => fixtureDir.set(e.value)}
        />
        <Btn variant="pill" active={reps() === 1} style={{ height: 26 }} onPress={() => reps.set(1)}>
          <Text class="text-[10.5px]">{t("common.oneRound")}</Text>
        </Btn>
        <Btn variant="pill" active={reps() === 2} style={{ height: 26 }} onPress={() => reps.set(2)}>
          <Text class="text-[10.5px]">{t("chat.twoRounds")}</Text>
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
            {runningJob() ? t("status.replayRunning") : t("action.runRealReplay")}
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
