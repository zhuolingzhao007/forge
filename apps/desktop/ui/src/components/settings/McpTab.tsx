import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import { parseArgsLines, parseEnvLines, validateMcpImportJson, validateMcpServerInput, type McpScope } from "../../lib/settings";
import type { McpServerInfo } from "../../types";
import type { AppState } from "../../store";
import { Btn, Chip, Field, FormSelect, inputClass, Switch } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingsPage } from "./parts";

type McpView = "list" | "form" | "import";

export function McpTab(props: { s: AppState }) {
  const s = props.s;

  const view = signal<McpView>("list");
  const editingExisting = signal(false);
  const formScope = signal<McpScope>("global");
  const formName = signal("");
  const formCommand = signal("");
  const formArgs = signal("");
  const formEnv = signal("");
  const formClearEnv = signal(false);
  const formEnabled = signal(true);
  const formError = signal("");
  const saving = signal(false);
  const draftTesting = signal(false);
  const draftTestResult = signal<{ ok: boolean; text: string; tools: string[] } | null>(null);

  const importScope = signal<McpScope>("global");
  const importText = signal("");
  const importOverwrite = signal(false);
  const importError = signal("");
  const importing = signal(false);

  const confirmDeleteName = signal("");
  const testingName = signal("");
  const testResults = signal<Record<string, { ok: boolean; text: string; tools?: string[] }>>({});
  const sectionNotice = signal("");
  const openDirErr = signal("");

  const scopeOptions = () => {
    const items = [{ value: "global", title: "全局（mcp.json，所有项目可用）" }];
    if (s.project()) items.push({ value: "project", title: `当前项目（${s.project()!.name}/.mcp.json）` });
    return items;
  };

  const openAdd = () => {
    sectionNotice.set("");
    confirmDeleteName.set("");
    formError.set("");
    draftTestResult.set(null);
    formScope.set("global");
    formName.set("");
    formCommand.set("");
    formArgs.set("");
    formEnv.set("");
    formClearEnv.set(false);
    formEnabled.set(true);
    editingExisting.set(false);
    view.set("form");
  };

  const openEdit = (m: McpServerInfo) => {
    sectionNotice.set("");
    confirmDeleteName.set("");
    formError.set("");
    draftTestResult.set(null);
    formScope.set(m.source === "project" ? "project" : "global");
    formName.set(m.name);
    formCommand.set(m.command);
    formArgs.set((m.args || []).join("\n"));
    formEnv.set("");
    formClearEnv.set(false);
    formEnabled.set(m.enabled !== false);
    editingExisting.set(true);
    view.set("form");
  };

  const openImport = () => {
    sectionNotice.set("");
    confirmDeleteName.set("");
    importError.set("");
    importScope.set("global");
    importText.set("");
    importOverwrite.set(false);
    view.set("import");
  };

  const submitForm = async () => {
    if (saving()) return;
    const scope = formScope();
    const err = validateMcpServerInput({
      name: formName(),
      command: formCommand(),
      scope,
      hasProject: !!s.project(),
    });
    if (err) {
      formError.set(err);
      return;
    }
    const parsedEnv = parseEnvLines(formEnv());
    if (parsedEnv.error) {
      formError.set(parsedEnv.error);
      return;
    }
    const hasEnvInput = formEnv().trim().length > 0 || formClearEnv() || !editingExisting();
    saving.set(true);
    formError.set("");
    const res = await s.saveMcpServer({
      name: formName(),
      scope,
      command: formCommand(),
      args: parseArgsLines(formArgs()),
      enabled: formEnabled(),
      ...(hasEnvInput ? { env: parsedEnv.env } : { preserveEnv: true }),
    });
    saving.set(false);
    if (!res.ok) {
      formError.set(res.error || "保存 MCP 服务器失败");
      return;
    }
    view.set("list");
    sectionNotice.set(`已保存服务器 ${formName().trim()}，后续对话与团队任务自动生效`);
  };

  const testDraft = async () => {
    if (draftTesting()) return;
    const command = formCommand().trim();
    if (!command) {
      formError.set("请先填写启动命令 command 再测试");
      return;
    }
    const parsedEnv = parseEnvLines(formEnv());
    if (parsedEnv.error) {
      formError.set(parsedEnv.error);
      return;
    }
    formError.set("");
    draftTesting.set(true);
    draftTestResult.set(null);
    const preserveSavedEnv = editingExisting() && formEnv().trim() === "" && !formClearEnv();
    const res = await s.testMcpDraft({
      command,
      args: parseArgsLines(formArgs()),
      ...(preserveSavedEnv ? { useSavedEnvFor: formName().trim() } : { env: parsedEnv.env }),
      scope: formScope(),
    });
    draftTesting.set(false);
    draftTestResult.set(
      res.ok
        ? { ok: true, text: `连接成功 · ${res.tools.length} 个工具`, tools: res.tools }
        : { ok: false, text: `连接失败：${res.error || "未知错误"}`, tools: [] },
    );
  };

  const submitImport = async () => {
    if (importing()) return;
    const v = validateMcpImportJson(importText());
    if (!v.ok) {
      importError.set(v.error);
      return;
    }
    if (importScope() === "project" && !s.project()) {
      importError.set("当前没有打开的项目，请选择写入全局 mcp.json");
      return;
    }
    importing.set(true);
    importError.set("");
    const res = await s.importMcpServers({
      scope: importScope(),
      config: v.config,
      overwrite: importOverwrite(),
    });
    importing.set(false);
    if (!res.ok) {
      importError.set(res.error || "导入 MCP 服务器失败");
      return;
    }
    const imported = res.imported || [];
    const skipped = res.skipped || [];
    view.set("list");
    sectionNotice.set(
      imported.length === 0
        ? `没有新服务器被导入${skipped.length > 0 ? `：${skipped.length} 个同名服务器已保留原配置` : ""}`
        : `已导入 ${imported.length} 个服务器（${imported.join(", ")}）${skipped.length > 0 ? `；跳过 ${skipped.length} 个同名项（${skipped.join(", ")}）` : ""}`,
    );
  };

  const testOne = async (m: McpServerInfo) => {
    if (testingName()) return;
    testingName.set(m.name);
    testResults.update((map) => {
      const next = { ...map };
      delete next[m.name];
      return next;
    });
    const res = await s.testMcpServer(m);
    testingName.set("");
    const text = res.ok
      ? `连接成功 · ${res.tools.length} 个工具`
      : `连接失败：${res.error || "未知错误"}`;
    testResults.update((map) => ({ ...map, [m.name]: { ok: res.ok, text, tools: res.tools } }));
  };

  const importPreview = () => (importText().trim() ? validateMcpImportJson(importText()) : null);
  const importPreviewOk = () => {
    const p = importPreview();
    return p !== null && p.ok;
  };
  const importPreviewText = () => {
    const p = importPreview();
    if (p === null) return "";
    return p.ok ? `解析到 ${p.names.length} 个服务器：${p.names.join(", ")}` : p.error;
  };

  return (
    <SettingsPage
      title="MCP 服务器"
      description="外部工具服务器的接入、JSON 导入、启停与连接测试。"
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection
        title={
          view() === "form"
            ? editingExisting()
              ? `编辑 MCP 服务器：${formName()}`
              : "添加 MCP 服务器"
            : view() === "import"
              ? "从 JSON 导入 MCP 服务器"
              : "已配置服务器"
        }
        icon="terminal"
        action={
          <If
            when={view() !== "list"}
            else={
              <View class="flex-row items-center gap-1.5">
                <Btn variant="pill" onPress={() => {
                  openDirErr.set("");
                  void s.openPath(s.dataDir()).then((err) => { if (err) openDirErr.set("打开目录失败: " + err); });
                }} testID="mcp-open-global-dir">
                  <Icon name="folder-open" size={12} />
                  <Text class="text-[11.5px] text-foreground">全局配置目录</Text>
                </Btn>
                <Btn variant="pill" onPress={openImport} testID="mcp-import-open">
                  <Icon name="file" size={12} />
                  <Text class="text-[11.5px] text-foreground">导入 JSON</Text>
                </Btn>
                <Btn variant="primary" onPress={openAdd} testID="mcp-add">
                  <Icon name="plus" size={12} />
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>添加服务器</Text>
                </Btn>
              </View>
            }
          >
            <Btn variant="pill" onPress={() => view.set("list")} disabled={saving() || importing()} testID="mcp-editor-back">
              <Text class="text-[12px] text-foreground">返回列表</Text>
            </Btn>
          </If>
        }
        footnote={
          view() === "list"
            ? "合并规则与运行时一致：全局 mcp.json 先加载，项目 .mcp.json 同名项覆盖全局（含停用状态）。配置保存后立即对后续工具调用生效；模型通过 mcp_list_tools / mcp_call 调用，审批与沙箱受「权限与安全」约束。当前仅支持 stdio 类型。"
            : undefined
        }
      >
        <If when={view() === "form"}>
          <View class="flex-col gap-2.5 px-3.5 py-3">
            <View class="flex-row gap-2.5">
              <View class="flex-1">
                <Field label="写入位置">
                  <FormSelect
                    value={formScope()}
                    items={scopeOptions()}
                    onChange={(v) => formScope.set(v === "project" ? "project" : "global")}
                    accessibilityLabel="MCP 写入位置"
                    testID="mcp-scope"
                  />
                </Field>
              </View>
              <View class="flex-1">
                <Field label="服务器名称">
                  <Input
                    value={formName()}
                    onChange={(e) => { formName.set(e.value); draftTestResult.set(null); }}
                    readonly={editingExisting()}
                    placeholder="例如 filesystem"
                    accessibilityLabel="MCP 服务器名称"
                    testID="mcp-name"
                    class={inputClass}
                    style={{ height: 32 }}
                  />
                </Field>
              </View>
            </View>
            <Field label="启动命令 command">
              <Input
                value={formCommand()}
                onChange={(e) => { formCommand.set(e.value); draftTestResult.set(null); }}
                placeholder="npx 或 uvx 或绝对路径"
                accessibilityLabel="MCP 启动命令"
                testID="mcp-command"
                class={inputClass}
                style={{ height: 32 }}
              />
            </Field>
            <Field label="参数 args（每行一个，避免引号歧义）">
              <Input
                value={formArgs()}
                onChange={(e) => { formArgs.set(e.value); draftTestResult.set(null); }}
                placeholder={"-y\n@modelcontextprotocol/server-filesystem\n."}
                accessibilityLabel="MCP 参数"
                testID="mcp-args"
                multiline
                autoCorrect={false}
                autoCapitalize="none"
                class={inputClass}
                style={{ minHeight: 60, paddingVertical: 6 }}
              />
            </Field>
            <Field label={editingExisting() ? "环境变量 env（每行 KEY=VALUE；留空保留原环境变量）" : "环境变量 env（每行 KEY=VALUE，可选）"}>
              <Input
                value={formEnv()}
                onChange={(e) => { formEnv.set(e.value); if (e.value.trim()) formClearEnv.set(false); draftTestResult.set(null); }}
                placeholder={"API_KEY=sk-...\nREGION=us-west-2"}
                accessibilityLabel="MCP 环境变量"
                testID="mcp-env"
                multiline
                autoCorrect={false}
                autoCapitalize="none"
                class={inputClass}
                style={{ minHeight: 56, paddingVertical: 6 }}
              />
            </Field>
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-2">
                <Switch checked={formEnabled()} onChange={(v) => formEnabled.set(v)} label="启用该服务器" testID="mcp-form-enabled" />
                <Text class="text-[12px] text-foreground">启用该服务器</Text>
              </View>
              <If when={editingExisting()}>
                <Btn variant="pill" active={formClearEnv()} onPress={() => { formClearEnv.set(!formClearEnv()); if (!formClearEnv()) formEnv.set(""); draftTestResult.set(null); }} testID="mcp-clear-env">
                  <Text class="text-[11.5px]">{formClearEnv() ? "保存时将清空原环境变量（点此撤销）" : "清空原环境变量"}</Text>
                </Btn>
              </If>
            </View>
            <If when={formError() !== ""}>
              <Text class="text-[12px] text-danger" style={{ lineHeight: 17 }} testID="mcp-form-error">{formError()}</Text>
            </If>
            <If when={draftTestResult() !== null}>
              <View class="flex-col gap-2">
                <InlineAlert
                  tone={draftTestResult()!.ok ? "success" : "danger"}
                  text={draftTestResult()!.text}
                  testID="mcp-draft-test-result"
                />
                <If when={draftTestResult()!.tools.length > 0}>
                  <View class="flex-row items-center gap-1.5 flex-wrap">
                    <Each of={draftTestResult()!.tools.slice(0, 24)} key={(t) => t}>
                      {(t) => <Chip label={t()} />}
                    </Each>
                    <If when={draftTestResult()!.tools.length > 24}>
                      <Text class="text-[11px] text-faint">… 共 {draftTestResult()!.tools.length} 个工具</Text>
                    </If>
                  </View>
                </If>
              </View>
            </If>
            <View class="flex-row items-center justify-between gap-2 pt-0.5">
              <Btn
                variant="pill"
                disabled={saving() || draftTesting() || formCommand().trim() === ""}
                onPress={() => void testDraft()}
                testID="mcp-form-test"
              >
                <If when={draftTesting()} else={<Icon name="play" size={11} />}>
                  <View class="animate-spin motion-reduce:animate-none">
                    <Icon name="loader-circle" size={11} />
                  </View>
                </If>
                <Text class="text-[11.5px] text-foreground">{draftTesting() ? "测试中…" : "测试连接"}</Text>
              </Btn>
              <View class="flex-row items-center gap-2">
                <Btn variant="pill" onPress={() => view.set("list")} disabled={saving()} testID="mcp-form-cancel">
                  <Text class="text-[12px] text-foreground">取消</Text>
                </Btn>
                <Btn variant="primary" disabled={saving()} onPress={() => void submitForm()} testID="mcp-form-save">
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{saving() ? "保存中…" : "保存服务器"}</Text>
                </Btn>
              </View>
            </View>
          </View>
        </If>

        <If when={view() === "import"}>
          <View class="flex-col gap-2.5 px-3.5 py-3">
            <Field label="写入位置">
              <FormSelect
                value={importScope()}
                items={scopeOptions()}
                onChange={(v) => importScope.set(v === "project" ? "project" : "global")}
                accessibilityLabel="导入写入位置"
                testID="mcp-import-scope"
              />
            </Field>
            <Field label="配置 JSON（支持 Claude Desktop / Cursor 的 mcpServers 格式或按名称组织的对象）">
              <Input
                value={importText()}
                onChange={(e) => { importText.set(e.value); importError.set(""); }}
                placeholder={'{\n  "mcpServers": {\n    "filesystem": {\n      "command": "npx",\n      "args": ["-y", "@modelcontextprotocol/server-filesystem", "."]\n    }\n  }\n}'}
                accessibilityLabel="MCP 导入 JSON"
                testID="mcp-import-json"
                multiline
                autoCorrect={false}
                autoCapitalize="none"
                class={inputClass + " font-mono text-[11.5px]"}
                style={{ minHeight: 160, maxHeight: 260, paddingVertical: 8 }}
              />
            </Field>
            <If when={importPreview() !== null}>
              <Text
                class={"text-[12px] " + (importPreviewOk() ? "text-success" : "text-danger")}
                style={{ lineHeight: 17 }}
                testID="mcp-import-preview"
              >
                {importPreviewText()}
              </Text>
            </If>
            <View class="flex-row items-center gap-2">
              <Switch checked={importOverwrite()} onChange={(v) => importOverwrite.set(v)} label="覆盖同名服务器" testID="mcp-import-overwrite" />
              <Text class="text-[12px] text-foreground">覆盖同名服务器</Text>
            </View>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              关闭时，已存在的同名服务器会跳过并保留原配置。环境变量会写入本地 mcp.json，界面上仅显示变量名、不回显密钥值。
            </Text>
            <If when={importError() !== ""}>
              <InlineAlert tone="danger" text={importError()} testID="mcp-import-error" />
            </If>
            <View class="flex-row items-center justify-end gap-2">
              <Btn variant="pill" onPress={() => view.set("list")} disabled={importing()} testID="mcp-import-cancel">
                <Text class="text-[12px] text-foreground">取消</Text>
              </Btn>
              <Btn variant="primary" disabled={importing() || !importText().trim()} onPress={() => void submitImport()} testID="mcp-import-submit">
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                  {importing() ? "导入中…" : "导入服务器"}
                </Text>
              </Btn>
            </View>
          </View>
        </If>

        <If when={view() === "list"}>
          <If when={openDirErr() !== "" || s.mcpError() !== "" || sectionNotice() !== ""}>
            <View class="flex-col gap-2 p-3 border-b border-border">
              <If when={openDirErr() !== ""}>
                <InlineAlert tone="danger" text={openDirErr()} onDismiss={() => openDirErr.set("")} />
              </If>
              <If when={s.mcpError() !== ""}>
                <InlineAlert tone="danger" text={s.mcpError()} testID="mcp-error">
                  <Btn variant="pill" style={{ height: 26 }} onPress={() => void s.loadMcpServers()} testID="mcp-retry">
                    <Text class="text-[11.5px] text-foreground">重试加载</Text>
                  </Btn>
                </InlineAlert>
              </If>
              <If when={sectionNotice() !== ""}>
                <Text class="text-[11.5px] text-muted-foreground" testID="mcp-section-notice">{sectionNotice()}</Text>
              </If>
            </View>
          </If>
          <If when={s.mcpServers().length === 0}>
            <View class="px-3.5 py-4">
              <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                {s.mcpBusy() ? "正在读取 MCP 配置…" : "还没有配置 MCP 服务器。点击右上角「添加服务器」或「导入 JSON」接入 stdio 工具。"}
              </Text>
            </View>
          </If>
          <Each of={s.mcpServers()} key={(m) => m.name}>
            {(m, i) => (
              <View class={"flex-col" + (i() > 0 ? " border-t border-border" : "")}>
                <View class="flex-col gap-2 px-3.5 py-3">
                  <View class="flex-row items-center gap-2">
                    <Text class="font-mono text-[13px] text-foreground" style={{ fontWeight: 600 }}>{m().name}</Text>
                    <Chip label={m().source === "project" ? "项目 .mcp.json" : "全局 mcp.json"} tone={m().source === "project" ? "accent" : "default"} />
                    <Chip label={m().enabled !== false ? "已启用" : "已停用"} tone={m().enabled !== false ? "default" : "warning"} />
                    <View class="flex-1" />
                    <Switch
                      checked={m().enabled !== false}
                      onChange={(v) => void s.toggleMcpServer(m(), v)}
                      label={"启用 " + m().name}
                      testID={"mcp-toggle-" + m().name}
                    />
                  </View>
                  <Text class="font-mono text-[11.5px] text-muted-foreground truncate" style={{ minWidth: 0 }}>
                    {"$ " + [m().command, ...(m().args || [])].join(" ")}
                  </Text>
                  <If when={(m().envKeys || []).length > 0}>
                    <Text class="text-[11px] text-faint">环境变量：<Text class="font-mono">{(m().envKeys || []).join(", ")}</Text>（值不在界面展示）</Text>
                  </If>
                  <View class="flex-row items-center gap-2 flex-wrap">
                    <Btn
                      variant="pill"
                      disabled={testingName() !== ""}
                      onPress={() => void testOne(m())}
                      testID={"mcp-test-" + m().name}
                    >
                      <If when={testingName() === m().name} else={<Icon name="play" size={11} />}>
                        <View class="animate-spin motion-reduce:animate-none">
                          <Icon name="loader-circle" size={11} />
                        </View>
                      </If>
                      <Text class="text-[11.5px] text-foreground">{testingName() === m().name ? "测试中…" : "测试连接"}</Text>
                    </Btn>
                    <Btn variant="pill" onPress={() => openEdit(m())} testID={"mcp-edit-" + m().name}>
                      <Text class="text-[11.5px] text-foreground">编辑</Text>
                    </Btn>
                    <If
                      when={confirmDeleteName() === m().name}
                      else={
                        <Btn variant="pill" onPress={() => confirmDeleteName.set(m().name)} testID={"mcp-delete-" + m().name}>
                          <Text class="text-[11.5px] text-danger">删除</Text>
                        </Btn>
                      }
                    >
                      <InlineConfirm
                        prompt={`删除「${m().name}」配置？`}
                        confirmLabel="删除"
                        onCancel={() => confirmDeleteName.set("")}
                        onConfirm={() => {
                          void s.deleteMcpServer({ name: m().name, scope: m().source === "project" ? "project" : "global" }).then((res) => {
                            if (res.ok) confirmDeleteName.set("");
                          });
                        }}
                        testIDPrefix={"mcp-delete-" + m().name}
                      />
                    </If>
                  </View>
                  <If when={!!testResults()[m().name]}>
                    <View class="flex-col gap-1.5">
                      <InlineAlert
                        tone={testResults()[m().name]?.ok ? "success" : "danger"}
                        text={testResults()[m().name]?.text || ""}
                        testID={"mcp-test-result-" + m().name}
                      />
                      <If when={(testResults()[m().name]?.tools || []).length > 0}>
                        <View class="flex-row items-center gap-1.5 flex-wrap">
                          <Each of={(testResults()[m().name]?.tools || []).slice(0, 24)} key={(t) => t}>
                            {(t) => <Chip label={t()} />}
                          </Each>
                          <If when={(testResults()[m().name]?.tools || []).length > 24}>
                            <Text class="text-[11px] text-faint">… 共 {(testResults()[m().name]?.tools || []).length} 个</Text>
                          </If>
                        </View>
                      </If>
                    </View>
                  </If>
                </View>
              </View>
            )}
          </Each>
        </If>
      </GroupSection>
    </SettingsPage>
  );
}
