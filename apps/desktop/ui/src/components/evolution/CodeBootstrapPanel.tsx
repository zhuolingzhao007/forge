import { Disclosure } from "../../ui/Disclosure";
import { EntryView, SwitchView } from "../../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../../ui/motion";
import { computed, signal, Text, View } from "nsh";
import { Input, NativeInput } from "../../ui/input";
import type { EvolutionState } from "../../state/evolution";
import { Btn, Chip } from "../../ui/primitives";

function statusChip(status: string): { label: string; tone: "accent" | "success" | "warning" | "default" } {
  if (status === "running") return { label: "执行中", tone: "accent" };
  if (status === "completed") return { label: "已完成", tone: "success" };
  return { label: "失败/中断", tone: "warning" };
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
      s.codeNotice.set("请先填写想让 Forge 修改自身代码的需求描述");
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
          Forge 更新 Forge（代码级自举工作台）
        </Text>
        <Text class="text-[11px] text-faint flex-1 truncate">隔离层打补丁 · Seatbelt 沙箱编译 · 独立对照评测 · 人工激活</Text>
        <If when={s.codeActiveBundle() !== null}>
          <Btn
            variant="pill"
            onPress={() => void s.rollbackCodeBundle()}
            testID="code-active-rollback-btn"
          >
            <Text class="text-[11.5px]">一键回滚激活指针</Text>
          </Btn>
        </If>
      </View>

      {/* Active bundle state */}
      <View class="flex-col gap-1 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2" testID="code-active-bundle-box">
        <If
          when={s.codeActiveBundle() !== null}
          else={
            <Text class="text-[11.5px] text-muted-foreground">
              当前激活状态：运行原版 Forge（尚未激活任何自举 RuntimeBundle）
            </Text>
          }
        >
          <Text class="text-[11.5px] text-foreground" style={{ fontWeight: 600 }}>
            当前激活：bundle rev {s.codeActiveBundle()!.revision} · {s.codeActiveBundle()!.label} · v{s.codeActiveBundle()!.version}
          </Text>
          <Text class="font-mono text-[10.5px] text-faint truncate">
            产物目录 {String(s.codeActiveBundle()!.manifest?.desktop_ui?.bundle_dir || s.codeActiveBundle()!.manifest?.slot_path || "")}
          </Text>
          <If when={s.codeActiveBundle()!.manifest?.desktop_ui?.built === true}>
            <Text class="text-[10.5px] text-faint">
              桌面 UI：bundle.nshc 已打包 · 热更新文件{" "}
              {String(s.codeActiveBundle()!.manifest?.desktop_ui?.files?.length || 0)} 个
            </Text>
          </If>
          <If when={s.codeDesktopUiActive() !== null}>
            <Text class="text-[10.5px] text-accent">
              桌面 UI 热更新已应用：{String((s.codeDesktopUiActive()!.files as string[] | undefined)?.length || 0)} 个文件（旧文件已备份，可随回滚还原）
            </Text>
          </If>
        </If>
      </View>
      <Text class="text-[10.5px] text-muted-foreground" style={{ lineHeight: 15.5 }}>
        激活时会备份并更新包内的桌面源文件，开发宿主会重新加载。回滚会还原备份。Rust 核心和 Pi 源码改动需合并后分别重建客户端和运行时。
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
          让 AI 修改 Forge 自身源码
        </Text>
        <NativeInput
          class="w-full"
          multiline
          autoCorrect={false}
          autoCapitalize="none"
          style={{ minHeight: 72 }}
          value={instruction()}
          placeholder="描述要改 Forge 的哪个行为（例：在设置页显示当前激活的运行时包版本号）"
          testID="code-draft-instruction"
          onChange={(e) => instruction.set(e.value)}
        />
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn variant="primary" onPress={submitDraft} testID="code-draft-submit-btn">
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
              AI 读取真实源码并生成补丁
            </Text>
          </Btn>
          <Btn variant="pill" onPress={() => advancedOpen.set(!advancedOpen())} testID="code-draft-advanced-toggle">
            <Text class="text-[11.5px]">{advancedOpen() ? "收起高级选项" : "仓库路径 / 指定文件"}</Text>
          </Btn>
          <Btn variant="pill" onPress={() => manualOpen.set(!manualOpen())} testID="code-manual-toggle">
            <Text class="text-[11.5px]">{manualOpen() ? "收起手动补丁" : "手动提交补丁 JSON"}</Text>
          </Btn>
        </View>

        <Disclosure open={advancedOpen()} content={<View class="flex-col gap-1.5 pt-1">
            <Input
              class="h-[30px] w-full"
              value={repoInput()}
              placeholder={s.defaultForgeRepo() ? "Forge 仓库根：" + s.defaultForgeRepo() : "Forge 仓库根路径（默认自动定位）"}
              testID="code-draft-repo-input"
              onChange={(e) => repoInput.set(e.value)}
            />
            <Input
              class="h-[30px] w-full"
              value={pathsInput()}
              placeholder="指定源码文件（可选，逗号分隔，如 apps/desktop/ui/src/components/LabView.tsx；留空由模型挑选）"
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
              placeholder='{"files":[{"path":"crates/.../x.rs","content":"<完整替换后的文件内容>"}]}'
              testID="code-manual-json-input"
              onChange={(e) => manualJson.set(e.value)}
            />
            <View class="flex-row justify-end">
              <Btn variant="pill" disabled={manualSubmitting()} onPress={submitManual} testID="code-manual-submit-btn">
                <Text class="text-[11.5px]">校验路径并创建补丁提案</Text>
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
