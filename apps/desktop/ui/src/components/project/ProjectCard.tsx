import { signal, Text, View } from "nsh";
import type { ProjectPhase } from "../../api/generated";
import type { StoreCore } from "../../state/core";
import type { ProjectSetup } from "../../state/project";
import { Btn, Chip } from "../../ui/primitives";
import { SurfaceCard } from "../../ui/shadcn";
import { InlineConfirm } from "../settings/parts";
import { Disclosure } from "../../ui/Disclosure";
import { AnimatedIcon, EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";

const phaseLabels: Record<ProjectPhase, string> = {
  starting: "正在识别项目", scanning: "正在建立代码图", paused: "建图已暂停", ready: "代码图已就绪",
  failed: "建图失败", empty: "还没有源文件", unavailable: "项目目录不可用",
};

export function ProjectStatus(props: { state: ProjectSetup }) {
  const s = props.state;
  const phase = () => s.projectOverview()?.phase || "starting";
  const busy = () => phase() === "scanning" || phase() === "starting";
  return (
    <View class="flex-row items-center gap-2 flex-wrap">
      <SwitchView identity={phase()} preset={DETAIL_IN}><Chip label={phaseLabels[phase()]} tone={phase() === "ready" ? "success" : busy() ? "accent" : "warning"} /></SwitchView>
      <If when={busy() || phase() === "paused"}>
        <Btn variant="pill" disabled={s.projectBusy()} testID={busy() ? "project-pause" : "project-resume"}
          onPress={() => void s.prepareProject({ action: busy() ? "pause" : "resume" })}>
          <Text class="text-[12px] text-foreground">{busy() ? "暂停" : "继续"}</Text>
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
          <Text class="text-[12px] text-foreground">重新检查</Text>
        </Btn>
        <If when={s.projectOverview()?.phase === "unavailable"}>
          <Btn variant="pill" disabled={s.projectBusy()} testID="project-relocate" onPress={() => void s.rebindProject()}>
            <Text class="text-[12px] text-foreground">重新定位</Text>
          </Btn>
          <If when={s.projectOverview()?.replaced}>
            <If when={confirm()} else={
              <Btn variant="pill" disabled={s.projectBusy()} testID="project-replace" onPress={() => confirm.set(true)}>
                <Text class="text-[12px] text-foreground">作为新项目打开</Text>
              </Btn>
            }>
              <InlineConfirm prompt="为此目录创建独立项目？" confirmLabel="确认重新绑定" busy={s.projectBusy()}
                onConfirm={() => { confirm.set(false); void s.rebindProject(true); }} onCancel={() => confirm.set(false)}
                testIDPrefix="project-replace" />
            </If>
          </If>
        </If>
      </View>
    </View>
  );
}

export function ProjectCard(props: { state: ProjectSetup & Pick<StoreCore, "project">; describe: () => void }) {
  const s = props.state;
  const data = s.projectOverview;
  const collapsed = () => !!data()?.collapsed;
  const summary = () => data()?.modules.slice(0, 4).map((m) => m.name).join(" · ") || s.project()?.root;
  return (
    <EntryView preset={CARD_IN} class="pt-4" style={{ width: "100%" }}>
      <SurfaceCard compact testID="project-card">
        <View class="flex-col gap-2">
          <View class="flex-row items-center gap-2 flex-wrap">
            <Text class="text-[14px] text-foreground flex-1 truncate" style={{ fontWeight: 600 }}>{s.project()?.name}</Text>
            <If when={!!data()}>
              <If when={!s.projectPanel()}><ProjectStatus state={s} /></If>
              <If when={data()?.phase !== "unavailable"}>
                <Btn variant="pill" testID="project-collapse" disabled={s.projectBusy()}
                  onPress={() => void s.prepareProject({ collapsed: !collapsed() })}>
                  <View class={"transition-transform duration-[220ms] motion-reduce:transition-none " + (collapsed() ? "rotate-0" : "rotate-90")}><AnimatedIcon identity={collapsed()} name="chevron-right" size={12} /></View>
                  <Text class="text-[12px] text-muted-foreground">{collapsed() ? "展开" : "收起"}</Text>
                </Btn>
              </If>
            </If>
          </View>
          <If when={!s.projectPanel() && (!!s.projectError() || data()?.phase === "unavailable")}>
            <EntryView preset={CARD_IN}><ProjectRecovery state={s} /></EntryView>
          </If>
          <If when={!data() && !s.projectError()}>
            <Text class="text-[12px] text-muted-foreground">正在识别项目…</Text>
          </If>
          <Disclosure open={!!data() && !collapsed() && data()?.phase !== "unavailable"} content={
            <View class="flex-col gap-2">
            <Text class="text-[12px] text-muted-foreground truncate">{summary()}</Text>
            <If when={!!data()?.currentPath}>
              <Text class="font-mono text-[11px] text-muted-foreground truncate">正在分析 {data()?.currentPath}</Text>
            </If>
            <If when={!!data()?.issues.length}>
              <Text class="text-[12px] text-warning truncate">{data()?.issues[0]}</Text>
            </If>
            <View class="flex-row flex-wrap gap-2">
              <If when={data()?.phase === "empty"}>
                <Btn variant="primary" testID="project-describe" onPress={props.describe}>
                  <Text class="text-[12px] text-primary-foreground">描述要创建的项目</Text>
                </Btn>
              </If>
              <Btn variant="pill" testID="project-structure" onPress={() => s.openProjectPanel("structure")}>
                <Text class="text-[12px] text-foreground">了解项目结构</Text>
              </Btn>
              <Btn variant="pill" testID="project-commands" onPress={() => s.openProjectPanel("commands")}>
                <Text class="text-[12px] text-foreground">检查开发环境 · {data()?.commands.length} 条命令</Text>
              </Btn>
              <Btn variant="pill" testID="project-rules" onPress={() => s.openProjectPanel("rules")}>
                <Text class="text-[12px] text-foreground">查看规则 · {data()?.rules.length}</Text>
              </Btn>
              <Btn variant="pill" testID="project-graph" onPress={() => s.openProjectPanel("graph")}>
                <Text class="text-[12px] text-foreground">查看范围 · {data()?.files} 个文件</Text>
              </Btn>
            </View>
            </View>
          } />
        </View>
      </SurfaceCard>
    </EntryView>
  );
}
