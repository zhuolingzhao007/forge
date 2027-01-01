import { Dialog } from "../../ui/overlays";
import { Scroll, signal, Text, View } from "nsh";
import { DiffView } from "nsh/base";
import { Input, Textarea } from "../../ui/input";
import type { ProjectRuleTarget } from "../../api/generated";
import type { ProjectPanel, ProjectSetup } from "../../state/project";
import type { AppState } from "../../store";
import { graphFreshnessLabel, projectPathLabel } from "../../ui/format";
import { Btn, Chip, IconBtn } from "../../ui/primitives";
import { GroupSection, InlineAlert, SettingRow } from "../settings/parts";
import { ProjectRecovery, ProjectStatus } from "./ProjectCard";
import { t, msgKey, type MessageKey } from "../../i18n";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { VerificationCard } from "../../ui/cards";

const panels: { id: ProjectPanel; title: MessageKey }[] = [
  { id: "structure", title: msgKey("project.structure") }, { id: "rules", title: msgKey("project.rulesTitle") },
  { id: "commands", title: msgKey("settings.devEnvironment") }, { id: "graph", title: msgKey("graph.indexTitle") },
];

function ProjectEditor(props: { state: ProjectSetup; target: ProjectRuleTarget }) {
  const s = props.state;
  const rules = props.target === "AGENTS.md";
  const draft = rules ? s.projectDraft : s.configDraft;
  const preview = () => s.rulePreview()?.target === props.target ? s.rulePreview() : null;
  const title = signal(t("knowledge.structureConventionsTitle"));
  return (
    <View class="flex-col gap-2">
      <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
        {rules ? t("evolution.candidateRules") : t("verify.editConfigTitle")}
      </Text>
      <If when={rules && !!s.projectAnalysis()}>
        <Text class="text-[11px] text-muted-foreground">
          {t("graph.aiAnalysisMeta", { rev: s.projectAnalysis()?.revision ?? 0, sources: (s.projectAnalysis()?.sources || []).join(", ") })}
        </Text>
        <If when={s.projectAnalysis()?.revision !== s.projectOverview()?.revision}>
          <InlineAlert tone="warning" text={t("graph.updatedReviewNote")} />
        </If>
      </If>
      <Textarea class="font-mono" style={{ height: 140, paddingVertical: 8 }}
        value={draft()} onChange={(e) => s.editProjectDraft(props.target, e.value)}
        accessibilityLabel={rules ? t("evolution.candidateRules") : t("verify.configTitle")} testID={rules ? "project-draft" : "project-config"}
        placeholder={rules ? t("knowledge.conventionsInputHint") : t("verify.tomlCommandsHintEnter")} />
      <If when={rules}>
        <Text class="text-[11px] text-muted-foreground">{t("knowledge.sameTitleNote")}</Text>
      </If>
      <View class="flex-row gap-2 flex-wrap items-center">
        <If when={rules}>
          <Input style={{ height: 30, flex: 1, minWidth: 120 }} testID="project-knowledge-title"
            accessibilityLabel={t("knowledge.projectTitleLabel")} value={title()} onChange={(e) => title.set(e.value)} />
          <Btn variant="pill" testID="project-knowledge" disabled={s.projectSaving() || !draft().trim() || !title().trim()}
            onPress={() => void s.saveProjectKnowledge(title())}>
            <Text class="text-[12px] text-foreground">{t("knowledge.saveToProject")}</Text>
          </Btn>
        </If>
        <Btn variant="pill" disabled={s.projectSaving() || !draft().trim()} testID="project-preview"
          onPress={() => void s.previewProjectRule(props.target)}>
          <Text class="text-[12px] text-foreground">{rules ? t("knowledge.previewAppendAgents") : t("action.previewConfigDiff")}</Text>
        </Btn>
      </View>
      <If when={!!preview()}>
        <InlineAlert tone="warning" text={rules
          ? t("evolution.ruleMergeHint")
          : t("project.configUpdateDiffDesc")} />
        <DiffView patch={preview()?.diff || ""} layout="unified" inline="word" language={rules ? "markdown" : "toml"}
          fontSize={12} lineHeight={18} style={{ height: 180 }} testID="project-rule-diff" />
        <View class="flex-row gap-2 justify-end">
          <Btn variant="pill" onPress={() => s.rulePreview.set(null)} testID="project-cancel-preview">
            <Text class="text-[12px] text-foreground">{t("action.cancel")}</Text>
          </Btn>
          <Btn variant="primary" disabled={s.projectSaving()} onPress={() => void s.applyProjectRule()} testID="project-apply">
            <Text class="text-[12px] text-primary-foreground">{t("action.confirmWriteTo", { target: props.target })}</Text>
          </Btn>
        </View>
      </If>
    </View>
  );
}

function Structure(props: { state: ProjectSetup }) {
  const s = props.state;
  const data = s.projectOverview;
  const modulePath = signal(data()?.module || "");
  const select = (path: string) => {
    modulePath.set(path);
    void s.prepareProject({ module: path });
  };
  return (
    <View class="flex-col gap-4">
      <GroupSection title={t("project.modulesTitle")} icon="layers" footnote={t("verify.selectModuleHint")}>
        <SettingRow label={t("common.allModules")} description={data()?.git ? t("git.workspaceTitle") : t("common.localDirectory")}>
          <Btn variant="pill" active={!data()?.module} disabled={s.projectBusy()} onPress={() => select("")} testID="project-module-all">
            <Text class="text-[12px] text-foreground">{data()?.module ? t("action.viewAll") : t("common.currentScope")}</Text>
          </Btn>
        </SettingRow>
        <Each of={data()?.modules || []} key={(m) => m.path}>
          {(m) => (
            <SettingRow label={m().name} description={[m().path, ...m().markers].join(" · ")} divided>
              <Btn variant="pill" active={m().path === data()?.module} disabled={s.projectBusy()}
                onPress={() => select(m().path)} testID={"project-module-" + m().path}>
                <Text class="text-[12px] text-foreground">{data()?.module === m().path ? t("common.currentScope") : t("common.selectModule")}</Text>
              </Btn>
            </SettingRow>
          )}
        </Each>
        <View class="flex-row gap-2 p-3 items-center border-t border-border">
          <Input style={{ flex: 1, height: 32 }} value={modulePath()} onChange={(e) => modulePath.set(e.value)}
            placeholder={t("project.subdirectoryPlaceholder")} accessibilityLabel={t("common.moduleRelativePath")} testID="project-module-path" />
          <Btn variant="pill" disabled={s.projectBusy() || !modulePath().trim()} onPress={() => select(modulePath().trim())} testID="project-module-save">
            <Text class="text-[12px] text-foreground">{t("action.useThisDirectory")}</Text>
          </Btn>
        </View>
      </GroupSection>
      <GroupSection title={t("common.aiAnalysis")} icon="sparkles">
        <SettingRow label={t("evolution.generateDevRules")} description={t("knowledge.generateRulesHint")}>
          <Btn variant="pill" disabled={s.projectSaving() || s.projectBusy() || data()?.phase === "scanning" || data()?.phase === "starting"}
            onPress={() => void s.analyzeProject()} testID="project-analyze">
            <Text class="text-[12px] text-foreground">{s.projectSaving() ? t("status.workingLabel") : s.projectDraft() ? t("knowledge.reanalyzeReplaceDraft") : t("common.aiAnalysis")}</Text>
          </Btn>
        </SettingRow>
      </GroupSection>
    </View>
  );
}

function Environment(props: { state: ProjectSetup }) {
  const s = props.state;
  const data = s.projectOverview;
  return (
    <View class="flex-col gap-4">
      <GroupSection title={t("verify.discoveredCommands") + " · " + (data()?.module || t("common.allModules"))} icon="terminal"
        footnote={t("verify.availabilityNote")}
        action={
          <Btn variant="pill" size="sm" disabled={s.envVerifyBusy()} testID="project-verify" onPress={() => void s.runEnvironmentVerify("L2")}>
            <Text class="text-[12px] text-foreground">{s.envVerifyBusy() ? t("status.verifyingTitle") : t("action.runVerification")}</Text>
          </Btn>
        }>
        <If when={!data()?.commands.length}>
          <Text class="text-[12px] text-muted-foreground p-3">{t("verify.noCommandsFoundVerification")}</Text>
        </If>
        <Each of={data()?.commands || []} key="index">
          {(cmd, i) => (
            <SettingRow label={[cmd().program, ...cmd().args].join(" ")}
              description={t("common.dirSourceLabel", { cwd: cmd().cwd, source: cmd().source })} divided={i() > 0}>
              <Chip label={cmd().available ? t("status.availableTitle") : t("error.missingTool", { program: cmd().program })} tone={cmd().available ? "success" : "warning"} />
            </SettingRow>
          )}
        </Each>
        <If when={s.envVerifyError()}>
          <Text class="text-xs text-danger px-2.5">{s.envVerifyError()}</Text>
        </If>
        <If when={s.envVerifyResult()}>
          <View class="px-2.5 pb-2">
            <VerificationCard item={() => s.envVerifyResult()!} />
          </View>
        </If>
      </GroupSection>
      <ProjectEditor state={s} target=".agent/project.toml" />
    </View>
  );
}

function GraphSettings(props: { state: ProjectSetup & Pick<AppState, "selectNav"> }) {
  const s = props.state;
  const data = s.projectOverview;
  return (
    <View class="flex-col gap-4">
      <GroupSection title={t("graph.indexScope")} icon="git-branch">
        <SettingRow label={data()?.root || ""} description={
          t("knowledge.indexStats", { files: data()?.files ?? 0, total: data()?.total ?? 0, symbols: data()?.symbols ?? 0, skipped: data()?.skipped ?? 0 })
        }>
          <Btn variant="pill" disabled={s.projectBusy()} onPress={() => void s.prepareProject({ action: "rebuild" })} testID="project-rebuild">
            <Text class="text-[12px] text-foreground">{t("action.rebuild")}</Text>
          </Btn>
        </SettingRow>
        <SettingRow divided label={(data()?.activeProvider === "external" ? t("graph.externalCodeGraph") : t("graph.builtInGraph")) + " · " + t("common.revLabel", { rev: data()?.revision ?? 0 })}
          description={graphFreshnessLabel(data()?.freshness) + (data()?.currentPath ? " · " + t("status.analyzingPath", { path: data()?.currentPath }) : "")}>
          <Btn variant="pill" testID="project-search" onPress={() => { s.projectPanel.set(null); s.selectNav("graph"); }}>
            <Text class="text-[12px] text-foreground">{t("graph.mapTitle")}</Text>
          </Btn>
        </SettingRow>
        <If when={!!data()?.recent.length}>
          <SettingRow label={t("evolution.recentFilesTitle")} description={data()?.recent.join("\n")} divided />
        </If>
      </GroupSection>
      <GroupSection title={t("graph.engineTitle")}>
        <SettingRow label={t("common.preferredEngine")} description={t("graph.fallbackEngineNote")}>
          <Btn variant="pill" active={data()?.provider === "builtin"} disabled={s.projectBusy()} testID="project-builtin"
            onPress={() => void s.prepareProject({ provider: "builtin" })}>
            <Text class="text-[12px] text-foreground">{t("common.builtIn")}</Text>
          </Btn>
          <Btn variant="pill" active={data()?.provider === "external"} disabled={s.projectBusy()} testID="project-external"
            onPress={() => void s.prepareProject({ provider: "external" })}>
            <Text class="text-[12px] text-foreground">{t("graph.externalCodeGraph")}</Text>
          </Btn>
        </SettingRow>
        <If when={data()?.provider === "external" && !data()?.externalAvailable}>
          <SettingRow divided label={t("graph.initCodeGraph")} description={t("graph.codegraphInitDesc")}>
            <Btn variant="pill" disabled={s.projectBusy()} testID="project-external-init"
              onPress={() => void s.prepareProject({ action: "externalInit" })}>
              <Text class="text-[12px] text-foreground">{t("action.initialize")}</Text>
            </Btn>
          </SettingRow>
        </If>
      </GroupSection>
    </View>
  );
}

export function ProjectDialog(props: { state: ProjectSetup & Pick<AppState, "project" | "selectNav"> }) {
  const s = props.state;
  const data = s.projectOverview;
  const close = () => s.projectPanel.set(null);
  return (
    <Dialog open={s.projectPanel() !== null} role="dialog" accessibilityLabel={t("project.setupTitle")}
      style={{ flex: 1 }} onOpenChange={(e) => { if (!e.open) close(); }} onCancel={close}>
      <View class="fixed inset-0" style={{ backgroundColor: "rgba(16,24,40,0.35)" }} onPress={close} />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{ width: 760, maxWidth: "94%", height: 660, maxHeight: "88%" }}>
          <View class="flex-row items-center gap-3 px-4 py-3 border-b border-border">
            <View class="flex-col flex-1 gap-1" style={{ minWidth: 0 }}>
              <Text class="text-[14px] text-foreground truncate" style={{ fontWeight: 600 }}>{t("project.setupTitle")} · {s.project()?.name}</Text>
              <Text class="text-[11px] text-muted-foreground truncate">{projectPathLabel(s.project()?.root || "")}</Text>
            </View>
            <If when={!!data()}><ProjectStatus state={s} /></If>
            <IconBtn name="x" label={t("action.closeProjectSetup")} onPress={close} testID="project-close" />
          </View>
          <View class="flex-row gap-2 items-center flex-wrap px-4 py-3">
            <Each of={panels} key={(p) => p.id}>
              {(panel) => (
                <Btn variant="pill" active={s.projectPanel() === panel().id} testID={"project-tab-" + panel().id}
                  onPress={() => s.openProjectPanel(panel().id)}>
                  <Text class="text-[12px] text-foreground">{t(panel().title)}</Text>
                </Btn>
              )}
            </Each>
          </View>
          <Scroll class="flex-1" style={{ minHeight: 0 }}>
            <View class="flex-col gap-4 px-4 pb-4">
              <If when={!!s.projectError() || data()?.phase === "unavailable"}>
                <ProjectRecovery state={s} />
              </If>
              <If when={!!data() && data()?.phase !== "unavailable"}>
                <If when={!!data()?.issues.length}>
                  <InlineAlert tone="warning" text={data()?.issues.join("\n")} />
                </If>
                <SwitchView identity={s.projectPanel() ?? ""} preset={DETAIL_IN} class="flex-1 flex-col" style={{ minWidth: 0, minHeight: 0 }}>
                  <If when={s.projectPanel() === "structure"}><Structure state={s} /></If>
                  <If when={s.projectPanel() === "commands"}><Environment state={s} /></If>
                  <If when={s.projectPanel() === "graph"}><GraphSettings state={s} /></If>
                  <If when={s.projectPanel() === "rules"}>
                    <ProjectEditor state={s} target="AGENTS.md" />
                    <GroupSection title={t("knowledge.existingRulesTitle")} icon="book-open">
                      <If when={!data()?.rules.length}>
                        <Text class="text-[12px] text-muted-foreground p-3">{t("project.noRulesFound")}</Text>
                      </If>
                      <Each of={data()?.rules || []} key={(rule) => rule.path}>
                        {(rule, i) => <SettingRow label={rule().path} description={rule().preview} divided={i() > 0} />}
                      </Each>
                    </GroupSection>
                  </If>
                </SwitchView>
              </If>
            </View>
          </Scroll>
          <If when={!!s.projectFeedback()}>
            <Text class="text-[12px] text-foreground border-t border-border px-4 py-3" testID="project-feedback">{s.projectFeedback()}</Text>
          </If>
        </View>
      </View>
    </Dialog>
  );
}
