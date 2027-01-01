import { SwitchView } from "../../ui/MotionView";
import { COLOR_MOTION_CLASS, DETAIL_IN } from "../../ui/motion";
import { computed, signal, Text, View } from "nsh";
import { Input } from "../../ui/input";
import type { StoreCore } from "../../state/core";
import type { EvolutionState } from "../../state/evolution";
import { EVOLUTION_LEVELS, type EvolutionLevelId } from "../../lib/evolutionLevels";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";

const PENDING = ["proposed", "candidate", "experimenting", "eligible", "awaiting_approval"];

export function LevelOverview(props: { state: EvolutionState & Pick<StoreCore, "settings"> }) {
  const s = props.state;
  const providerModelDraft = signal("");
  const selectedLevel = computed<EvolutionLevelId | "all">(
    () => (s.evolutionLevelFilter() || "all") as EvolutionLevelId | "all",
  );

  const pendingCountFor = (id: EvolutionLevelId) => {
    const meta = EVOLUTION_LEVELS.find((l) => l.id === id)!;
    return s.proposals().filter((p) => {
      if (!PENDING.includes(p.status)) return false;
      const hasCode = Boolean(p.proposed_change?.code_patch);
      if (id === "L5") return hasCode;
      if (hasCode) return false;
      return meta.targetKinds.includes(p.target_kind);
    }).length;
  };

  const activeMeta = computed(() => EVOLUTION_LEVELS.find((l) => l.id === selectedLevel()) || null);

  const toggleLevel = (id: EvolutionLevelId) => {
    s.setEvolutionLevelFilter(selectedLevel() === id ? "all" : id);
  };

  return (
    <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3 py-2.5" testID="evolution-level-overview">
      <View class="flex-row items-center gap-2">
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 650 }}>
          {t("evolution.levelsTitle")}
        </Text>
        <Text class="text-[11px] text-faint flex-1 truncate">{t("evolution.levelFilterHint")}</Text>
        <If when={selectedLevel() !== "all"}>
          <Btn variant="pill" size="xs" onPress={() => s.setEvolutionLevelFilter("all")} testID="level-filter-clear">
            <Text class="text-[11px]">{t("action.clearLevelFilter")}</Text>
          </Btn>
        </If>
      </View>

      <View class="flex-row gap-2">
        {EVOLUTION_LEVELS.map((lvl) => (
          <View
            class={
              "flex-1 flex-col gap-1 rounded-[8px] border px-2.5 py-2 " + COLOR_MOTION_CLASS + " " +
              (selectedLevel() === lvl.id ? "border-primary bg-surface-2" : "border-border bg-surface")
            }
            style={{ minWidth: 0, cursor: "pointer" }}
            testID={"level-card-" + lvl.id}
            role="button"
            accessibilityLabel={t(lvl.title)}
            accessibilityState={{ selected: selectedLevel() === lvl.id }}
            onPress={() => toggleLevel(lvl.id)}
          >
            <View class="flex-row items-center gap-1">
              <Chip label={lvl.id} tone={lvl.id === "L5" ? "warning" : "accent"} />
              <View class="flex-1" />
              <Text class="text-[10.5px] text-faint">{t("evolution.pendingReviewCount", { n: pendingCountFor(lvl.id) })}</Text>
            </View>
            <Text class="text-[11.5px] text-foreground truncate" style={{ fontWeight: 650 }}>
              {t(lvl.shortTitle)}
            </Text>
          </View>
        ))}
      </View>

      <If when={activeMeta() !== null}>
        <SwitchView identity={selectedLevel()} preset={DETAIL_IN} class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface-2 px-3 py-2" testID="level-detail-box">
          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>
            {activeMeta()!.id} · {t(activeMeta()!.title)}
          </Text>
          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
            {t("mission.whatChangesLabel")}{t(activeMeta()!.whatChanges)}
          </Text>
          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
            {t("common.effectiveScopeLabel")}{t(activeMeta()!.whereItTakesEffect)}
          </Text>
          <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
            {t("verify.howToVerifyLabel")}{t(activeMeta()!.howToVerify)}
          </Text>

          <If when={selectedLevel() === "L2"}>
            <View class="flex-row items-center gap-2 flex-wrap pt-1">
              <Btn
                variant="pill"
                onPress={() =>
                  void s.proposeRuntimeConfig({
                    targetKind: "workflow",
                    config: { pipeline: "quick", min_verify_level: 3 },
                    hypothesis: "默认采用 quick 流程模板，同时把合并前验证等级提高到 L3（只升不降）",
                  })
                }
                testID="level-quick-workflow"
              >
                <Text class="text-[11.5px]">{t("skills.exampleProposal")}</Text>
              </Btn>
            </View>
          </If>

          <If when={selectedLevel() === "L3"}>
            <View class="flex-row items-center gap-2 pt-1 flex-wrap">
              <Input
                class="h-[28px] flex-1 min-w-[200px]"
                value={providerModelDraft()}
                placeholder={t("settings.configuredModelHint")}
                testID="level-provider-model-input"
                onChange={(e) => providerModelDraft.set(e.value)}
              />
              <Btn
                variant="pill"
                onPress={() => {
                  const raw = providerModelDraft().trim() || String(s.settings().model || "");
                  void s.proposeRuntimeConfig({
                    targetKind: "provider",
                    config: { preferred_model: raw },
                    hypothesis: "默认模型路由偏好设为已配置模型 " + raw,
                  });
                }}
                testID="level-quick-provider"
              >
                <Text class="text-[11.5px]">{t("evolution.createRoutingProposal")}</Text>
              </Btn>
            </View>
          </If>

          <If when={selectedLevel() === "L4"}>
            <View class="flex-row items-center gap-2 pt-1 flex-wrap">
              <Btn
                variant="pill"
                onPress={() =>
                  void s.proposeRuntimeConfig({
                    targetKind: "tool",
                    config: { max_read_chars: 8000, default_command_timeout_secs: 45 },
                    hypothesis: "收紧单次 read_file 输出到 8000 字符、默认命令超时 45s 以减少上下文膨胀",
                  })
                }
                testID="level-quick-tool"
              >
                <Text class="text-[11.5px]">{t("evolution.proposalExampleLabel")}</Text>
              </Btn>
              <Btn
                variant="pill"
                onPress={() =>
                  void s.proposeRuntimeConfig({
                    targetKind: "runtime_component",
                    target_id: "runtime",
                    config: { max_concurrency: 2 },
                    hypothesis: "限制团队并发 worker 上限为 2，降低资源争抢",
                  } as { targetKind: string; config: Record<string, unknown>; hypothesis: string })
                }
                testID="level-quick-concurrency"
              >
                <Text class="text-[11.5px]">{t("evolution.exampleProposal")}</Text>
              </Btn>
            </View>
          </If>
        </SwitchView>
      </If>
    </View>
  );
}
