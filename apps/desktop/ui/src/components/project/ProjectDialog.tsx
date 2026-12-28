import { Scroll, signal, Text, View } from "nsh";
import { Dialog, DiffView, Input } from "nsh/base";
import type { ProjectRuleTarget } from "../../api/generated";
import type { ProjectPanel, ProjectSetup } from "../../state/project";
import type { AppState } from "../../store";
import { graphFreshnessLabel, projectPathLabel } from "../../ui/format";
import { Btn, Chip, IconBtn, inputClass } from "../../ui/primitives";
import { GroupSection, InlineAlert, SettingRow } from "../settings/parts";
import { ProjectRecovery, ProjectStatus } from "./ProjectCard";

const panels: { id: ProjectPanel; title: string }[] = [
  { id: "structure", title: "项目结构" }, { id: "rules", title: "项目规则" },
  { id: "commands", title: "开发环境" }, { id: "graph", title: "代码图" },
];

function ProjectEditor(props: { state: ProjectSetup; target: ProjectRuleTarget }) {
  const s = props.state;
  const rules = props.target === "AGENTS.md";
  const draft = rules ? s.projectDraft : s.configDraft;
  const preview = () => s.rulePreview()?.target === props.target ? s.rulePreview() : null;
  const title = signal("项目结构与开发约定");
  return (
    <View class="flex-col gap-2">
      <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
        {rules ? "候选规则" : "编辑验证配置 · .agent/project.toml"}
      </Text>
      <If when={rules && !!s.projectAnalysis()}>
        <Text class="text-[11px] text-muted-foreground">
          {"AI 解读 · 版本 " + s.projectAnalysis()?.revision + " · 来源 " + s.projectAnalysis()?.sources.join("、")}
        </Text>
        <If when={s.projectAnalysis()?.revision !== s.projectOverview()?.revision}>
          <InlineAlert tone="warning" text="代码图已更新，请按当前文件核对候选规则。" />
        </If>
      </If>
      <Input class={inputClass + " font-mono"} multiline style={{ height: 140, paddingVertical: 8 }}
        value={draft()} onChange={(e) => s.editProjectDraft(props.target, e.value)}
        accessibilityLabel={rules ? "候选规则" : "验证配置"} testID={rules ? "project-draft" : "project-config"}
        placeholder={rules ? "填写开发约定，或从「项目结构」发起 AI 解读" : "填写 TOML 格式的验证命令"} />
      <If when={rules}>
        <Text class="text-[11px] text-muted-foreground">相同标题会更新本项目的原知识条目。使用不同标题可另存一条。</Text>
      </If>
      <View class="flex-row gap-2 flex-wrap items-center">
        <If when={rules}>
          <Input class={inputClass} style={{ height: 30, flex: 1, minWidth: 120 }} testID="project-knowledge-title"
            accessibilityLabel="项目知识标题" value={title()} onChange={(e) => title.set(e.value)} />
          <Btn variant="pill" testID="project-knowledge" disabled={s.projectSaving() || !draft().trim() || !title().trim()}
            onPress={() => void s.saveProjectKnowledge(title())}>
            <Text class="text-[12px] text-foreground">存入项目知识</Text>
          </Btn>
        </If>
        <Btn variant="pill" disabled={s.projectSaving() || !draft().trim()} testID="project-preview"
          onPress={() => void s.previewProjectRule(props.target)}>
          <Text class="text-[12px] text-foreground">{rules ? "预览追加到 AGENTS.md" : "预览配置差异"}</Text>
        </Btn>
      </View>
      <If when={!!preview()}>
        <InlineAlert tone="warning" text={rules
          ? "将保留原有规则并追加以下内容。请对照已有规则核对语义冲突，冲突时先修改候选规则。"
          : "将按以下差异更新项目配置，请核对已有配置、命令和工作目录。"} />
        <DiffView patch={preview()?.diff || ""} layout="unified" inline="word" language={rules ? "markdown" : "toml"}
          fontSize={12} lineHeight={18} style={{ height: 180 }} testID="project-rule-diff" />
        <View class="flex-row gap-2 justify-end">
          <Btn variant="pill" onPress={() => s.rulePreview.set(null)} testID="project-cancel-preview">
            <Text class="text-[12px] text-foreground">取消</Text>
          </Btn>
          <Btn variant="primary" disabled={s.projectSaving()} onPress={() => void s.applyProjectRule()} testID="project-apply">
            <Text class="text-[12px] text-primary-foreground">确认写入 {props.target}</Text>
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
      <GroupSection title="项目模块" icon="layers" footnote="选择模块可查看对应的验证命令。也可以填写其他项目内的子目录。">
        <SettingRow label="全部模块" description={data()?.git ? "Git 工作区" : "本地目录"}>
          <Btn variant="pill" active={!data()?.module} disabled={s.projectBusy()} onPress={() => select("")} testID="project-module-all">
            <Text class="text-[12px] text-foreground">{data()?.module ? "查看全部" : "当前范围"}</Text>
          </Btn>
        </SettingRow>
        <Each of={data()?.modules || []} key={(m) => m.path}>
          {(m) => (
            <SettingRow label={m().name} description={[m().path, ...m().markers].join(" · ")} divided>
              <Btn variant="pill" active={m().path === data()?.module} disabled={s.projectBusy()}
                onPress={() => select(m().path)} testID={"project-module-" + m().path}>
                <Text class="text-[12px] text-foreground">{data()?.module === m().path ? "当前范围" : "选择模块"}</Text>
              </Btn>
            </SettingRow>
          )}
        </Each>
        <View class="flex-row gap-2 p-3 items-center border-t border-border">
          <Input class={inputClass} style={{ flex: 1, height: 32 }} value={modulePath()} onChange={(e) => modulePath.set(e.value)}
            placeholder="子目录，例如 apps/desktop/ui" accessibilityLabel="模块相对路径" testID="project-module-path" />
          <Btn variant="pill" disabled={s.projectBusy() || !modulePath().trim()} onPress={() => select(modulePath().trim())} testID="project-module-save">
            <Text class="text-[12px] text-foreground">使用此目录</Text>
          </Btn>
        </View>
      </GroupSection>
      <GroupSection title="AI 解读" icon="sparkles">
        <SettingRow label="生成候选开发规则" description="将项目概览、规则预览、README 摘要和符号位置发送给当前模型。结果可在项目规则中编辑。">
          <Btn variant="pill" disabled={s.projectSaving() || s.projectBusy() || data()?.phase === "scanning" || data()?.phase === "starting"}
            onPress={() => void s.analyzeProject()} testID="project-analyze">
            <Text class="text-[12px] text-foreground">{s.projectSaving() ? "处理中…" : s.projectDraft() ? "重新解读并替换草稿" : "AI 解读"}</Text>
          </Btn>
        </SettingRow>
      </GroupSection>
    </View>
  );
}

function Environment(props: { state: ProjectSetup & Pick<AppState, "selectNav"> }) {
  const s = props.state;
  const data = s.projectOverview;
  return (
    <View class="flex-col gap-4">
      <GroupSection title={"已发现的验证命令 · " + (data()?.module || "全部模块")} icon="terminal"
        footnote="此处只检查工具可用性。实际执行结果见验证页。"
        action={
          <Btn variant="pill" testID="project-verify" onPress={() => { s.projectPanel.set(null); s.selectNav("verify"); }}>
            <Text class="text-[12px] text-foreground">前往验证</Text>
          </Btn>
        }>
        <If when={!data()?.commands.length}>
          <Text class="text-[12px] text-muted-foreground p-3">尚未发现验证命令</Text>
        </If>
        <Each of={data()?.commands || []} key="index">
          {(cmd, i) => (
            <SettingRow label={[cmd().program, ...cmd().args].join(" ")}
              description={"目录 " + cmd().cwd + " · 来源 " + cmd().source} divided={i() > 0}>
              <Chip label={cmd().available ? "可执行" : "缺少工具 " + cmd().program} tone={cmd().available ? "success" : "warning"} />
            </SettingRow>
          )}
        </Each>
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
      <GroupSection title="索引范围" icon="git-branch">
        <SettingRow label={data()?.root || ""} description={
          data()?.files + " / " + data()?.total + " 个文件 · " + data()?.symbols + " 个符号 · 跳过 " + data()?.skipped + " 个文件"
        }>
          <Btn variant="pill" disabled={s.projectBusy()} onPress={() => void s.prepareProject({ action: "rebuild" })} testID="project-rebuild">
            <Text class="text-[12px] text-foreground">重建</Text>
          </Btn>
        </SettingRow>
        <SettingRow divided label={(data()?.activeProvider === "external" ? "外部 CodeGraph" : "内置代码图") + " · 版本 " + data()?.revision}
          description={graphFreshnessLabel(data()?.freshness) + (data()?.currentPath ? " · 正在分析 " + data()?.currentPath : "")}>
          <Btn variant="pill" testID="project-search" onPress={() => { s.projectPanel.set(null); s.selectNav("graph"); }}>
            <Text class="text-[12px] text-foreground">搜索符号</Text>
          </Btn>
        </SettingRow>
        <If when={!!data()?.recent.length}>
          <SettingRow label="最近处理的文件" description={data()?.recent.join("\n")} divided />
        </If>
      </GroupSection>
      <GroupSection title="代码图引擎">
        <SettingRow label="优先使用" description="外部引擎不可用时，Forge 会使用内置代码图。">
          <Btn variant="pill" active={data()?.provider === "builtin"} disabled={s.projectBusy()} testID="project-builtin"
            onPress={() => void s.prepareProject({ provider: "builtin" })}>
            <Text class="text-[12px] text-foreground">内置</Text>
          </Btn>
          <Btn variant="pill" active={data()?.provider === "external"} disabled={s.projectBusy()} testID="project-external"
            onPress={() => void s.prepareProject({ provider: "external" })}>
            <Text class="text-[12px] text-foreground">外部 CodeGraph</Text>
          </Btn>
        </SettingRow>
        <If when={data()?.provider === "external" && !data()?.externalAvailable}>
          <SettingRow divided label="初始化外部 CodeGraph" description="将在所选目录运行 CodeGraph 并创建 .codegraph/ 索引。">
            <Btn variant="pill" disabled={s.projectBusy()} testID="project-external-init"
              onPress={() => void s.prepareProject({ action: "externalInit" })}>
              <Text class="text-[12px] text-foreground">初始化</Text>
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
    <Dialog open={s.projectPanel() !== null} animation="fade" role="dialog" accessibilityLabel="项目初始化"
      style={{ flex: 1 }} onOpenChange={(e) => { if (!e.open) close(); }} onCancel={close}>
      <View class="fixed inset-0" style={{ backgroundColor: "rgba(16,24,40,0.35)" }} onPress={close} />
      <View class="fixed inset-0 items-center justify-center p-4" style={{ pointerEvents: "box-none" }}>
        <View class="flex-col overflow-hidden rounded-[14px] border border-border bg-surface"
          style={{ width: 760, maxWidth: "94%", height: 660, maxHeight: "88%" }}>
          <View class="flex-row items-center gap-3 px-4 py-3 border-b border-border">
            <View class="flex-col flex-1 gap-1" style={{ minWidth: 0 }}>
              <Text class="text-[14px] text-foreground truncate" style={{ fontWeight: 600 }}>项目初始化 · {s.project()?.name}</Text>
              <Text class="text-[11px] text-muted-foreground truncate">{projectPathLabel(s.project()?.root || "")}</Text>
            </View>
            <If when={!!data()}><ProjectStatus state={s} /></If>
            <IconBtn name="x" label="关闭项目初始化" onPress={close} testID="project-close" />
          </View>
          <View class="flex-row gap-2 items-center flex-wrap px-4 py-3">
            <Each of={panels} key={(p) => p.id}>
              {(panel) => (
                <Btn variant="pill" active={s.projectPanel() === panel().id} testID={"project-tab-" + panel().id}
                  onPress={() => s.openProjectPanel(panel().id)}>
                  <Text class="text-[12px] text-foreground">{panel().title}</Text>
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
                <If when={s.projectPanel() === "structure"}><Structure state={s} /></If>
                <If when={s.projectPanel() === "commands"}><Environment state={s} /></If>
                <If when={s.projectPanel() === "graph"}><GraphSettings state={s} /></If>
                <If when={s.projectPanel() === "rules"}>
                  <ProjectEditor state={s} target="AGENTS.md" />
                  <GroupSection title="已有规则与来源" icon="book-open">
                    <If when={!data()?.rules.length}>
                      <Text class="text-[12px] text-muted-foreground p-3">尚未发现项目规则</Text>
                    </If>
                    <Each of={data()?.rules || []} key={(rule) => rule.path}>
                      {(rule, i) => <SettingRow label={rule().path} description={rule().preview} divided={i() > 0} />}
                    </Each>
                  </GroupSection>
                </If>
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
