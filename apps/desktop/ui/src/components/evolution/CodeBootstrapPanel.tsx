import { Disclosure } from "../../ui/Disclosure";
import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { computed, signal, Text, View } from "nsh";
import { Input, NativeInput } from "../../ui/input";
import type { EvolutionState } from "../../state/evolution";
import { Btn, Chip } from "../../ui/primitives";
import { t } from "../../i18n";

function statusChip(status: string): { label: string; tone: "accent" | "success" | "warning" | "default" } {
  if (status === "running") return { label: t("status.runningTitle"), tone: "accent" };
  if (status === "completed") return { label: t("status.completed"), tone: "success" };
  return { label: t("status.failedOrInterrupted"), tone: "warning" };
}

export function CodeBootstrapPanel(props: { state: EvolutionState }) {
  const s = props.state;
  const instruction = signal("");
  const repoInput = signal("");
  const pathsInput = signal("");
  const manualJson = signal("");
  const manualSubmitting = signal(false);
  const advancedOpen = signal(false);
  const manualOpen = signal(false);

  const effectiveRepo = () => repoInput().trim() || s.defaultForgeRepo() || "";

  const codeJobs = computed(() =>
    Object.values(s.evolutionJobs())
      .filter((j) => String(j.kind || "").startsWith("code_"))
      .sort((a, b) => b.startedAt - a.startedAt)
      .slice(0, 3),
  );

  const submitDraft = () => {
    const text = instruction().trim();
    if (!text) {
      s.codeNotice.set(t("evolution.selfChangePromptHint"));
      return;
    }
    const paths = pathsInput()
      .split(/[,，\n]/)
      .map((p) => p.trim())
      .filter(Boolean);
    void s.draftCodePatch({
      instruction: text,
      targetPaths: paths.length ? paths : undefined,
      forgeRepo: effectiveRepo() || undefined,
    });
  };

  const submitManual = async () => {
    const text = manualJson();
    if (!text.trim() || manualSubmitting()) return;
    manualSubmitting.set(true);
    try {
      const id = await s.proposeCodePatch({ forgeRepo: effectiveRepo() || undefined, codePatchText: text });
      if (id && manualJson() === text) manualJson.set("");
    } finally {
      manualSubmitting.set(false);
    }
  };

  return (
    <View
      class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID="code-bootstrap-panel"
    >
      <View class="flex-row items-center gap-2 flex-wrap">
        <Chip label="L5" tone="warning" />
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 650 }}>
          {t("lab.selfBootstrapTitle")}
        </Text>
        <Text class="text-[11px] text-faint flex-1 truncate">{t("evolution.pipelineTagline")}</Text>
        <If when={s.codeActiveBundle() !== null}>
          <Btn
            variant="pill"
            onPress={() => void s.rollbackCodeBundle()}
            testID="code-active-rollback-btn"
          >
            <Text class="text-[11.5px]">{t("evolution.rollbackPointer")}</Text>
          </Btn>
        </If>
      </View>

      {/* Active bundle state */}
      <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2" testID="code-active-bundle-box">
        <If
          when={s.codeActiveBundle() !== null}
          else={
            <Text class="text-[11.5px] text-muted-foreground">
              {t("lab.stockForgeActiveState")}
            </Text>
          }
        >
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 600 }}>
            {t("settings.activeBundleLabel", { rev: s.codeActiveBundle()!.revision, label: s.codeActiveBundle()!.label, version: s.codeActiveBundle()!.version })}
          </Text>
          <Text class="font-mono text-[10.5px] text-faint truncate">
            {t("lab.artifactDirectory")} {String(s.codeActiveBundle()!.manifest?.desktop_ui?.bundle_dir || s.codeActiveBundle()!.manifest?.slot_path || "")}
          </Text>
          <If when={s.codeActiveBundle()!.manifest?.desktop_ui?.built === true}>
            <Text class="text-[10.5px] text-faint">
              {t("evolution.desktopBundleInfo", { n: String(s.codeActiveBundle()!.manifest?.desktop_ui?.files?.length || 0) })}
            </Text>
          </If>
          <If when={s.codeDesktopUiActive() !== null}>
            <Text class="text-[10.5px] text-accent">
              {t("evolution.hotUpdateApplied", { n: String((s.codeDesktopUiActive()!.files as string[] | undefined)?.length || 0) })}
            </Text>
          </If>
        </If>
      </View>
      <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 15.5 }}>
        {t("evolution.activationNote")}
      </Text>

      <If when={s.codeNotice() !== ""}>
        <View class="rounded-[8px] border border-border bg-surface px-2.5 py-2" testID="code-bootstrap-notice">
          <Text class="text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
            {s.codeNotice()}
          </Text>
        </View>
      </If>

      {/* AI patch drafting */}
      <View class="flex-col gap-2 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2.5">
        <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>
          {t("settings.selfModifyForge")}
        </Text>
        <NativeInput
          class="w-full"
          multiline
          autoCorrect={false}
          autoCapitalize="none"
          style={{ minHeight: 72 }}
          value={instruction()}
          placeholder={t("evolution.changePromptPlaceholder")}
          testID="code-draft-instruction"
          onChange={(e) => instruction.set(e.value)}
        />
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn variant="primary" onPress={submitDraft} testID="code-draft-submit-btn">
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
              {t("action.aiGeneratePatch")}
            </Text>
          </Btn>
          <Btn variant="pill" onPress={() => advancedOpen.set(!advancedOpen())} testID="code-draft-advanced-toggle">
            <Text class="text-[11.5px]">{advancedOpen() ? t("action.hideAdvancedOptions") : t("git.repoPathLabel")}</Text>
          </Btn>
          <Btn variant="pill" onPress={() => manualOpen.set(!manualOpen())} testID="code-manual-toggle">
            <Text class="text-[11.5px]">{manualOpen() ? t("action.hideManualPatch") : t("action.submitPatchJson")}</Text>
          </Btn>
        </View>

        <Disclosure open={advancedOpen()} content={<View class="flex-col gap-1.5 pt-1">
            <Input
              class="h-[30px] w-full"
              value={repoInput()}
              placeholder={s.defaultForgeRepo() ? t("settings.forgeRepoRootLabel", { path: s.defaultForgeRepo() }) : t("settings.forgeRepoRoot")}
              testID="code-draft-repo-input"
              onChange={(e) => repoInput.set(e.value)}
            />
            <Input
              class="h-[30px] w-full"
              value={pathsInput()}
              placeholder={t("lab.sourceFilesHint")}
              testID="code-draft-paths-input"
              onChange={(e) => pathsInput.set(e.value)}
            />
          </View>} />

        <Disclosure open={manualOpen()} content={<View class="flex-col gap-1.5 pt-1">
            <NativeInput
              class="w-full"
              multiline
              autoCorrect={false}
              autoCapitalize="none"
              style={{ minHeight: 110 }}
              value={manualJson()}
              placeholder={t("evolution.fullFilePayload")}
              testID="code-manual-json-input"
              onChange={(e) => manualJson.set(e.value)}
            />
            <View class="flex-row justify-end">
              <Btn variant="pill" disabled={manualSubmitting()} onPress={submitManual} testID="code-manual-submit-btn">
                <Text class="text-[11.5px]">{t("evolution.validateAndPropose")}</Text>
              </Btn>
            </View>
          </View>} />
      </View>

      {/* Job progress */}
      <Each of={codeJobs()} key={(j) => j.id}>
        {(job) => {
          const st = () => statusChip(job().status);
          return (
            <EntryView preset={CARD_IN} class="flex-col"><SwitchView identity={job().status + ":" + job().stage} preset={DETAIL_IN} class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2" testID={"code-job-card-" + job().id}>
              <View class="flex-row items-center gap-2">
                <Chip label={st().label} tone={st().tone} />
                <Text class="text-[11.5px] text-foreground flex-1 truncate">{job().stage}</Text>
                <Text class="font-mono text-[10px] text-faint">{job().kind}</Text>
              </View>
              <Each of={job().progressLog.slice(-3)} key="index">
                {(line) => (
                  <Text class="font-mono text-[10.5px] text-muted-foreground" style={{ lineHeight: 15 }}>
                    {line()}
                  </Text>
                )}
              </Each>
              <If when={job().status === "failed" && !!job().error}>
                <Text class="text-[11px] text-danger" style={{ lineHeight: 16 }} testID={"code-job-error-" + job().id}>
                  {String(job().error || "").slice(0, 1200)}
                </Text>
              </If>
            </SwitchView></EntryView>
          );
        }}
      </Each>
    </View>
  );
}
