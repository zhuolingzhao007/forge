import { signal, Text, View } from "nsh";
import type { ProjectPhase } from "../../api/generated";
import type { Project } from "../../types";
import type { StoreCore } from "../../state/core";
import type { ProjectSetup } from "../../state/project";
import { Btn, Chip } from "../../ui/primitives";
import { SurfaceCard } from "../../ui/shadcn";
import { InlineConfirm } from "../settings/parts";
import { Disclosure } from "../../ui/Disclosure";
import { AnimatedIcon, EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { t, msgKey, type MessageKey } from "../../i18n";

const phaseLabels: Record<ProjectPhase, MessageKey> = {
  starting: msgKey("project.detectingLabel"), scanning: msgKey("status.buildingCodeGraph"), paused: msgKey("graph.buildPaused"), ready: msgKey("graph.codeGraphReady"),
  failed: msgKey("graph.buildFailed"), empty: msgKey("project.noSourceFiles"), unavailable: msgKey("error.projectDirUnavailable"),
};

export function ProjectStatus(props: { state: ProjectSetup }) {
  const s = props.state;
  const phase = () => s.projectOverview()?.phase || "starting";
  const busy = () => phase() === "scanning" || phase() === "starting";
  return (
    <View class="flex-row items-center gap-2 flex-wrap">
      <SwitchView identity={phase()} preset={DETAIL_IN}><Chip label={t(phaseLabels[phase()])} tone={phase() === "ready" ? "success" : busy() ? "accent" : "warning"} /></SwitchView>
      <If when={busy() || phase() === "paused"}>
        <Btn variant="pill" disabled={s.projectBusy()} testID={busy() ? "project-pause" : "project-resume"}
          onPress={() => void s.prepareProject({ action: busy() ? "pause" : "resume" })}>
          <Text class="text-[12px] text-foreground">{busy() ? t("action.pause") : t("action.continue")}</Text>
        </Btn>
      </If>
    </View>
  );
}

export function ProjectRecovery(props: { state: ProjectSetup }) {
  const s = props.state;
  const confirm = signal(false);
  return (
    <View class="flex-col gap-2">
      <Text class="text-[12px] text-warning">{s.projectError() || s.projectOverview()?.issues.join("\n")}</Text>
      <View class="flex-row gap-2 flex-wrap">
        <Btn variant="pill" disabled={s.projectBusy()} testID="project-retry" onPress={() => void s.prepareProject({ action: "start" })}>
          <Text class="text-[12px] text-foreground">{t("action.recheck")}</Text>
        </Btn>
        <If when={s.projectOverview()?.phase === "unavailable"}>
          <Btn variant="pill" disabled={s.projectBusy()} testID="project-relocate" onPress={() => void s.rebindProject()}>
            <Text class="text-[12px] text-foreground">{t("action.relocate")}</Text>
          </Btn>
          <If when={s.projectOverview()?.replaced}>
            <If when={confirm()} else={
              <Btn variant="pill" disabled={s.projectBusy()} testID="project-replace" onPress={() => confirm.set(true)}>
                <Text class="text-[12px] text-foreground">{t("action.openAsNewProject")}</Text>
              </Btn>
            }>
              <InlineConfirm prompt={t("project.createSeparateConfirm")} confirmLabel={t("action.confirmRebind")} busy={s.projectBusy()}
                onConfirm={() => { confirm.set(false); void s.rebindProject(true); }} onCancel={() => confirm.set(false)}
                testIDPrefix="project-replace" />
            </If>
          </If>
        </If>
      </View>
    </View>
  );
}

export function ProjectCard(props: {
  state: ProjectSetup & Pick<StoreCore, "project"> & { requestRemoveProject: (p: Project) => void };
  describe: () => void;
}) {
  const s = props.state;
  const data = s.projectOverview;
  const collapsed = () => !!data()?.collapsed;
  const summary = () => data()?.modules.slice(0, 4).map((m) => m.name).join(" · ") || s.project()?.root;
  return (
    <EntryView preset={CARD_IN} style={{ width: "100%" }}>
      <SurfaceCard compact flush testID="project-card" class="flex-col rounded-xl border border-border bg-surface overflow-hidden">
        <View class="flex-col px-4 py-3 gap-2">
          <View class="flex-row items-center gap-2 flex-wrap">
            <Text class="text-sm text-foreground flex-1 truncate font-semibold">{s.project()?.name}</Text>
            <If when={!!data()}>
              <If when={!s.projectPanel()}><ProjectStatus state={s} /></If>
              <If when={data()?.phase !== "unavailable"}>
                <Btn variant="pill" testID="project-collapse" disabled={s.projectBusy()}
                  onPress={() => void s.prepareProject({ collapsed: !collapsed() })}>
                  <View class={"transition-transform duration-[220ms] motion-reduce:transition-none " + (collapsed() ? "rotate-0" : "rotate-90")}><AnimatedIcon identity={collapsed()} name="chevron-right" size={12} /></View>
                  <Text class="text-[12px] text-muted-foreground">{collapsed() ? t("action.expand") : t("action.collapse")}</Text>
                </Btn>
              </If>
              <Btn
                variant="pill"
                size="sm"
                testID="project-remove-entry"
                onPress={() => {
                  const current = s.project();
                  if (current) s.requestRemoveProject(current);
                }}
              >
                <Text class="text-xs text-muted-foreground">{t("project.removeAction")}</Text>
              </Btn>
            </If>
          </View>
          <If when={!s.projectPanel() && (!!s.projectError() || data()?.phase === "unavailable")}>
            <EntryView preset={CARD_IN}><ProjectRecovery state={s} /></EntryView>
          </If>
          <If when={!data() && !s.projectError()}>
            <Text class="text-[12px] text-muted-foreground">{t("project.detectingProject")}</Text>
          </If>
          <Disclosure open={!!data() && !collapsed() && data()?.phase !== "unavailable"} content={
            <View class="flex-col gap-2">
            <Text class="text-xs text-muted-foreground truncate">{summary()}</Text>
            <If when={!!data()?.currentPath}>
              <Text class="font-mono text-[11px] text-muted-foreground truncate">{t("status.analyzingPath", { path: data()?.currentPath || "" })}</Text>
            </If>
            <If when={!!data()?.issues.length}>
              <Text class="text-[12px] text-warning truncate">{data()?.issues[0]}</Text>
            </If>
            <View class="flex-row flex-wrap gap-2">
              <If when={data()?.phase === "empty"}>
                <Btn variant="primary" testID="project-describe" onPress={props.describe}>
                  <Text class="text-[12px] text-primary-foreground">{t("project.describePlaceholder")}</Text>
                </Btn>
              </If>
              <Btn variant="pill" testID="project-structure" onPress={() => s.openProjectPanel("structure")}>
                <Text class="text-[12px] text-foreground">{t("project.structureTitle")}</Text>
              </Btn>
              <Btn variant="pill" testID="project-commands" onPress={() => s.openProjectPanel("commands")}>
                <Text class="text-[12px] text-foreground">{t("project.devEnvCheckSummary", { n: data()?.commands.length ?? 0 })}</Text>
              </Btn>
              <Btn variant="pill" testID="project-rules" onPress={() => s.openProjectPanel("rules")}>
                <Text class="text-[12px] text-foreground">{t("knowledge.viewRulesCount", { n: data()?.rules.length ?? 0 })}</Text>
              </Btn>
              <Btn variant="pill" testID="project-graph" onPress={() => s.openProjectPanel("graph")}>
                <Text class="text-[12px] text-foreground">{t("graph.viewScope", { n: data()?.files ?? 0 })}</Text>
              </Btn>
            </View>
            </View>
          } />
        </View>
      </SurfaceCard>
    </EntryView>
  );
}
