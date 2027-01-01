import { signal, Text, View } from "nsh";
import { Input, NativeInput } from "../../ui/input";
import { Icon } from "ui-native";
import { parseArgsLines, parseEnvLines, validateMcpImportJson, validateMcpServerInput, type McpScope } from "../../lib/settings";
import type { McpServerInfo } from "../../types";
import type { AppState } from "../../store";
import { Btn, Chip, Field, FormSelect, Switch } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingsPage } from "./parts";
import { t } from "../../i18n";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";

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
    const items = [{ value: "global", title: t("settings.mcp.scopeGlobalLabel") }];
    if (s.project()) items.push({ value: "project", title: t("settings.mcpCurrentProject", { name: s.project()!.name }) });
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
      formError.set(res.error || t("error.saveMcpServerFailed"));
      return;
    }
    view.set("list");
    sectionNotice.set(t("settings.serverSavedNote", { name: formName().trim() }));
  };

  const testDraft = async () => {
    if (draftTesting()) return;
    const command = formCommand().trim();
    if (!command) {
      formError.set(t("settings.mcp.enterCommandFirstHint"));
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
        ? { ok: true, text: t("status.connectedToolsCount", { n: res.tools.length }), tools: res.tools }
        : { ok: false, text: t("error.connectionFailed", { err: res.error || t("error.unknown") }), tools: [] },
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
      importError.set(t("settings.noProjectMcpHint"));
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
      importError.set(res.error || t("error.importMcpFailed"));
      return;
    }
    const imported = res.imported || [];
    const skipped = res.skipped || [];
    view.set("list");
    const skipNote = skipped.length > 0 ? t("common.skippedDuplicates", { n: skipped.length, names: skipped.join(", ") }) : "";
    const emptyNote = skipped.length > 0 ? t("settings.mcpDuplicateServersKept", { n: skipped.length }) : "";
    sectionNotice.set(
      imported.length === 0
        ? t("settings.noNewServersImported", { note: emptyNote })
        : t("settings.serversImported", { n: imported.length, names: imported.join(", "), note: skipNote }),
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
      ? t("status.connectedToolsCount", { n: res.tools.length })
      : t("error.connectionFailed", { err: res.error || t("error.unknown") });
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
    return p.ok ? t("settings.parsedServersCount", { n: p.names.length, names: p.names.join(", ") }) : p.error;
  };

  return (
    <SettingsPage
      title={t("settings.mcpServers")}
      description={t("settings.mcpSectionDesc")}
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection
        title={
          view() === "form"
            ? editingExisting()
              ? t("settings.editMcpServer", { name: formName() })
              : t("action.addMcpServer")
            : view() === "import"
              ? t("settings.mcp.importFromJson")
              : t("settings.configuredServers")
        }
        icon="terminal"
        action={
          <If
            when={view() !== "list"}
            else={
              <View class="flex-row items-center gap-1.5">
                <Btn variant="pill" onPress={() => {
                  openDirErr.set("");
                  void s.openPath(s.dataDir()).then((err) => { if (err) openDirErr.set(t("error.openDirectoryFailed", { err })); });
                }} testID="mcp-open-global-dir">
                  <Icon name="folder-open" size={12} />
                  <Text class="text-[11.5px] text-foreground">{t("settings.globalConfigDir")}</Text>
                </Btn>
                <Btn variant="pill" onPress={openImport} testID="mcp-import-open">
                  <Icon name="file" size={12} />
                  <Text class="text-[11.5px] text-foreground">{t("action.importJson")}</Text>
                </Btn>
                <Btn variant="primary" onPress={openAdd} testID="mcp-add">
                  <Icon name="plus" size={12} />
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("action.addServer")}</Text>
                </Btn>
              </View>
            }
          >
            <Btn variant="pill" onPress={() => view.set("list")} disabled={saving() || importing()} testID="mcp-editor-back">
              <Text class="text-[12px] text-foreground">{t("action.backToList")}</Text>
            </Btn>
          </If>
        }
        footnote={
          view() === "list"
            ? t("settings.mcpMergeRulesDesc")
            : undefined
        }
      >
        <SwitchView identity={view()} preset={DETAIL_IN} class="flex-col" style={{ minWidth: 0 }}>
        <If when={view() === "form"}>
          <View class="flex-col gap-2.5 px-3.5 py-3">
            <View class="flex-row gap-2.5">
              <View class="flex-1">
                <Field label={t("knowledge.targetFileLabel")}>
                  <FormSelect
                    value={formScope()}
                    items={scopeOptions()}
                    onChange={(v) => formScope.set(v === "project" ? "project" : "global")}
                    accessibilityLabel={t("settings.mcpTargetFile")}
                    testID="mcp-scope"
                  />
                </Field>
              </View>
              <View class="flex-1">
                <Field label={t("settings.serverNameLabel")}>
                  <Input
                    value={formName()}
                    onChange={(e) => { formName.set(e.value); draftTestResult.set(null); }}
                    readonly={editingExisting()}
                    placeholder={t("settings.mcpExampleHint")}
                    accessibilityLabel={t("settings.mcpServerNameLabel")}
                    testID="mcp-name"
                    style={{ height: 32 }}
                  />
                </Field>
              </View>
            </View>
            <Field label={t("settings.startupCommandLabel")}>
              <Input
                value={formCommand()}
                onChange={(e) => { formCommand.set(e.value); draftTestResult.set(null); }}
                placeholder={t("settings.mcpCommandPlaceholder")}
                accessibilityLabel={t("settings.mcp.commandLabel")}
                testID="mcp-command"
                style={{ height: 32 }}
              />
            </Field>
            <Field label={t("common.argsLabel")}>
              <NativeInput
                value={formArgs()}
                onChange={(e) => { formArgs.set(e.value); draftTestResult.set(null); }}
                placeholder={"-y\n@modelcontextprotocol/server-filesystem\n."}
                accessibilityLabel={t("settings.mcp.argsLabel")}
                testID="mcp-args"
                multiline
                autoCorrect={false}
                autoCapitalize="none"
                style={{ minHeight: 60, paddingVertical: 6 }}
              />
            </Field>
            <Field label={editingExisting() ? t("settings.mcp.envLabel") : t("settings.envVarsLabel")}>
              <NativeInput
                value={formEnv()}
                onChange={(e) => { formEnv.set(e.value); if (e.value.trim()) formClearEnv.set(false); draftTestResult.set(null); }}
                placeholder={"API_KEY=sk-...\nREGION=us-west-2"}
                accessibilityLabel={t("settings.mcpEnvLabel")}
                testID="mcp-env"
                multiline
                autoCorrect={false}
                autoCapitalize="none"
                style={{ minHeight: 56, paddingVertical: 6 }}
              />
            </Field>
            <View class="flex-row items-center justify-between gap-2">
              <View class="flex-row items-center gap-2">
                <Switch checked={formEnabled()} onChange={(v) => formEnabled.set(v)} label={t("action.enableServer")} testID="mcp-form-enabled" />
                <Text class="text-[12px] text-foreground">{t("action.enableServer")}</Text>
              </View>
              <If when={editingExisting()}>
                <Btn variant="pill" active={formClearEnv()} onPress={() => { formClearEnv.set(!formClearEnv()); if (!formClearEnv()) formEnv.set(""); draftTestResult.set(null); }} testID="mcp-clear-env">
                  <Text class="text-[11.5px]">{formClearEnv() ? t("settings.mcp.envClearWarning") : t("settings.clearEnvVars")}</Text>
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
                      <Text class="text-[11px] text-faint">{t("chat.toolsTotal", { n: draftTestResult()!.tools.length })}</Text>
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
                <Text class="text-[11.5px] text-foreground">{draftTesting() ? t("status.testing") : t("action.testConnection")}</Text>
              </Btn>
              <View class="flex-row items-center gap-2">
                <Btn variant="pill" onPress={() => view.set("list")} disabled={saving()} testID="mcp-form-cancel">
                  <Text class="text-[12px] text-foreground">{t("action.cancel")}</Text>
                </Btn>
                <Btn variant="primary" disabled={saving()} onPress={() => void submitForm()} testID="mcp-form-save">
                  <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{saving() ? t("status.savingLabel") : t("settings.saveServer")}</Text>
                </Btn>
              </View>
            </View>
          </View>
        </If>

        <If when={view() === "import"}>
          <View class="flex-col gap-2.5 px-3.5 py-3">
            <Field label={t("knowledge.targetFileLabel")}>
              <FormSelect
                value={importScope()}
                items={scopeOptions()}
                onChange={(v) => importScope.set(v === "project" ? "project" : "global")}
                accessibilityLabel={t("settings.importTargetLabel")}
                testID="mcp-import-scope"
              />
            </Field>
            <Field label={t("settings.mcp.configJsonLabel")}>
              <NativeInput
                value={importText()}
                onChange={(e) => { importText.set(e.value); importError.set(""); }}
                placeholder={'{\n  "mcpServers": {\n    "filesystem": {\n      "command": "npx",\n      "args": ["-y", "@modelcontextprotocol/server-filesystem", "."]\n    }\n  }\n}'}
                accessibilityLabel={t("settings.mcpImportJson")}
                testID="mcp-import-json"
                multiline
                autoCorrect={false}
                autoCapitalize="none"
                class="font-mono text-[11.5px]"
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
              <Switch checked={importOverwrite()} onChange={(v) => importOverwrite.set(v)} label={t("settings.overwriteServers")} testID="mcp-import-overwrite" />
              <Text class="text-[12px] text-foreground">{t("settings.overwriteServers")}</Text>
            </View>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
              {t("settings.mcpImportNote")}
            </Text>
            <If when={importError() !== ""}>
              <InlineAlert tone="danger" text={importError()} testID="mcp-import-error" />
            </If>
            <View class="flex-row items-center justify-end gap-2">
              <Btn variant="pill" onPress={() => view.set("list")} disabled={importing()} testID="mcp-import-cancel">
                <Text class="text-[12px] text-foreground">{t("action.cancel")}</Text>
              </Btn>
              <Btn variant="primary" disabled={importing() || !importText().trim()} onPress={() => void submitImport()} testID="mcp-import-submit">
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                  {importing() ? t("status.importing") : t("action.importServers")}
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
                  <Btn variant="pill" onPress={() => void s.loadMcpServers()} testID="mcp-retry">
                    <Text class="text-[11.5px] text-foreground">{t("action.retryLoading")}</Text>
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
                {s.mcpBusy() ? t("status.loadingMcpConfig") : t("settings.noMcpServersHint")}
              </Text>
            </View>
          </If>
          <Each of={s.mcpServers()} key={(m) => m.name}>
            {(m, i) => (
              <View class={"flex-col" + (i() > 0 ? " border-t border-border" : "")}>
                <View class="flex-col gap-2 px-3.5 py-3">
                  <View class="flex-row items-center gap-2">
                    <Text class="font-mono text-xs text-foreground font-semibold flex-1 min-w-0 truncate">{m().name}</Text>
                    <Chip label={m().source === "project" ? t("settings.projectMcpJson") : t("settings.globalMcpJson")} tone={m().source === "project" ? "accent" : "default"} />
                    <Chip label={m().enabled !== false ? t("status.enabledTitle") : t("status.disabledTitle")} tone={m().enabled !== false ? "default" : "warning"} />
                    <Switch
                      checked={m().enabled !== false}
                      onChange={(v) => void s.toggleMcpServer(m(), v)}
                      label={t("action.enableNamed", { name: m().name })}
                      testID={"mcp-toggle-" + m().name}
                    />
                  </View>
                  <Text class="font-mono text-[11.5px] text-muted-foreground truncate" style={{ minWidth: 0 }}>
                    {"$ " + [m().command, ...(m().args || [])].join(" ")}
                  </Text>
                  <If when={(m().envKeys || []).length > 0}>
                    <Text class="text-[11px] text-faint">{t("common.envVarsLabel")}<Text class="font-mono">{(m().envKeys || []).join(", ")}</Text>{t("settings.envValueHidden")}</Text>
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
                      <Text class="text-[11.5px] text-foreground">{testingName() === m().name ? t("status.testing") : t("action.testConnection")}</Text>
                    </Btn>
                    <Btn variant="pill" onPress={() => openEdit(m())} testID={"mcp-edit-" + m().name}>
                      <Text class="text-[11.5px] text-foreground">{t("action.editTitle")}</Text>
                    </Btn>
                    <If
                      when={confirmDeleteName() === m().name}
                      else={
                        <Btn variant="pill" onPress={() => confirmDeleteName.set(m().name)} testID={"mcp-delete-" + m().name}>
                          <Text class="text-[11.5px] text-danger">{t("action.delete")}</Text>
                        </Btn>
                      }
                    >
                      <InlineConfirm
                        prompt={t("settings.deleteConfigConfirm", { name: m().name })}
                        confirmLabel={t("action.delete")}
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
                            <Text class="text-[11px] text-faint">{t("common.moreTotal", { n: (testResults()[m().name]?.tools || []).length })}</Text>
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
        </SwitchView>
      </GroupSection>
    </SettingsPage>
  );
}
