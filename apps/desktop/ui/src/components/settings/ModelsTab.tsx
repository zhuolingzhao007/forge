import { signal, Scroll, Text, token, View } from "nsh";
import { Input, Textarea } from "../../ui/input";
import { Icon } from "ui-native";
import {
  buildDefaultModelSelectItems,
  filterModelsByQuery,
  filterProvidersByQuery,
  matchesModelQuery,
  modelValue,
  parseModelValue,
} from "../../lib/models";
import { THINKING_LEVEL_OPTIONS } from "../../lib/options";
import type { AppState } from "../../store";
import { Btn, Chip, Field, FormSelect, ListRow } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingRow, SettingsPage } from "./parts";
import { t, msgKey, isMessageKey } from "../../i18n";

const API_OPTIONS = [
  { value: "openai-completions", title: msgKey("settings.models.openaiCompletions") },
  { value: "openai-responses", title: "OpenAI Responses" },
  { value: "anthropic-messages", title: "Anthropic Messages" },
  { value: "google-generative-ai", title: "Google Generative AI" },
  { value: "mistral-conversations", title: "Mistral Conversations" },
  { value: "azure-openai-responses", title: "Azure OpenAI Responses" },
  { value: "bedrock-converse-stream", title: "Bedrock Converse Stream" },
  { value: "google-vertex", title: "Google Vertex" },
];

export function ModelsTab(props: { s: AppState }) {
  const s = props.s;

  const selectedId = signal("");
  const editorOpen = signal(false);
  const editingExisting = signal(false);
  const formId = signal("");
  const formName = signal("");
  const formBaseUrl = signal("");
  const formApi = signal("openai-completions");
  const formApiKey = signal("");
  const formClearKey = signal(false);
  const formModels = signal("");
  const formError = signal("");
  const detailError = signal("");
  const saving = signal(false);
  const deleting = signal(false);
  const importing = signal(false);
  const refreshing = signal(false);
  const confirmDelete = signal(false);
  const modelHint = signal("");
  const providerQuery = signal("");
  const modelFilter = signal<{ provider: string; text: string }>({ provider: "", text: "" });

  const filteredProviders = () =>
    filterProvidersByQuery(s.providers(), providerQuery(), (p) =>
      s.models().filter((m) => m.provider === p.id),
    );
  const resolvedSelectedId = () => {
    const list = filteredProviders();
    const cur = selectedId();
    if (cur && list.some((p) => p.id === cur)) return cur;
    const defaultProvider = parseModelValue(s.settings().model)?.provider || "";
    if (!cur && defaultProvider && list.some((p) => p.id === defaultProvider)) return defaultProvider;
    return list.length > 0 ? list[0].id : "";
  };
  const providerInfo = () => s.providers().find((p) => p.id === resolvedSelectedId());
  const providerModels = () => {
    const id = resolvedSelectedId();
    return s.models().filter((m) => m.provider === id);
  };
  const filteredModels = () => filterModelsByQuery(providerModels(), modelQuery());
  const modelQuery = () => {
    const f = modelFilter();
    return f.provider === resolvedSelectedId() ? f.text : "";
  };
  const showAutoRow = () => matchesModelQuery("auto", "Auto 自动选择", modelQuery());
  const visibleRowCount = () => filteredModels().length + (showAutoRow() ? 1 : 0);
  const modelListHeight = () => Math.min(212, Math.max(36, visibleRowCount() * 34 + 12));

  const modelItems = () => buildDefaultModelSelectItems(s.providers(), s.models());

  const selectProvider = (id: string) => {
    selectedId.set(id);
    editorOpen.set(false);
    confirmDelete.set(false);
    formError.set("");
    detailError.set("");
    modelFilter.set({ provider: id, text: "" });
  };

  const setModelQuery = (text: string) => {
    modelFilter.set({ provider: resolvedSelectedId(), text });
  };

  const setDefaultModel = async (value: string, label: string) => {
    modelHint.set("");
    const ok = await s.saveSettings({ model: value });
    if (ok) modelHint.set(t("settings.defaultModelSet", { label }));
  };

  const openAdd = () => {
    providerQuery.set("");
    confirmDelete.set(false);
    formError.set("");
    formApiKey.set("");
    formClearKey.set(false);
    editingExisting.set(false);
    formId.set("");
    formName.set("");
    formBaseUrl.set("");
    formApi.set("openai-completions");
    formModels.set("");
    editorOpen.set(true);
  };

  const openEdit = () => {
    const info = providerInfo();
    if (!info) {
      detailError.set(t("settings.selectProviderFirst"));
      return;
    }
    detailError.set("");
    formError.set("");
    formApiKey.set("");
    formClearKey.set(false);
    editingExisting.set(true);
    formId.set(info.id);
    formName.set(info.name && info.name !== info.id ? info.name : "");
    formBaseUrl.set(info.baseUrl || "");
    formApi.set(info.api || "openai-completions");
    formModels.set(
      providerModels()
        .map((m) => (m.name && m.name !== m.id ? `${m.id} | ${m.name}` : m.id))
        .join("\n"),
    );
    editorOpen.set(true);
  };

  const parseModels = () => {
    const out: { id: string; name?: string }[] = [];
    const seen = new Set<string>();
    for (const raw of formModels().split(/[\n,]+/)) {
      const [idPart, namePart] = raw.split("|").map((x) => x.trim());
      if (!idPart || seen.has(idPart)) continue;
      seen.add(idPart);
      out.push(namePart ? { id: idPart, name: namePart } : { id: idPart });
    }
    return out;
  };

  const submitProvider = async () => {
    if (saving()) return;
    const id = formId().trim();
    const baseUrl = formBaseUrl().trim();
    const models = parseModels();
    if (!id || !/^[A-Za-z0-9._-]+$/.test(id)) return formError.set(t("error.providerIdInvalid"));
    if (!baseUrl.startsWith("https://") && !baseUrl.startsWith("http://")) {
      return formError.set(t("error.baseUrlInvalid"));
    }
    if (models.length === 0) return formError.set(t("settings.modelIdRequired"));
    saving.set(true);
    formError.set("");
    const result = await s.saveProvider({
      id,
      name: formName().trim() || undefined,
      baseUrl,
      api: formApi(),
      apiKey: formApiKey().trim() || undefined,
      clearApiKey: formClearKey(),
      models,
    });
    saving.set(false);
    if (!result.ok) {
      formError.set(result.error || t("error.saveProviderFailed"));
      return;
    }
    editorOpen.set(false);
    selectedId.set(id);
    modelHint.set(result.message || t("settings.providerSavedLabel", { id }));
  };

  const removeProvider = async () => {
    const info = providerInfo();
    if (!info || deleting()) return;
    deleting.set(true);
    detailError.set("");
    const result = await s.deleteProvider(info.id);
    deleting.set(false);
    confirmDelete.set(false);
    if (!result.ok) {
      detailError.set(result.error || t("error.deleteProviderFailed"));
      return;
    }
    const first = s.providers()[0];
    selectedId.set(first ? first.id : "");
    modelHint.set(result.message || t("settings.models.providerDeleted", { id: info.id }));
  };

  const importLegacy = async () => {
    if (importing()) return;
    importing.set(true);
    const result = await s.importLegacyProviders();
    importing.set(false);
    if (!result.ok) {
      detailError.set(result.error || t("error.piImportFailed"));
      return;
    }
    if (!providerInfo() && s.providers()[0]) selectedId.set(s.providers()[0].id);
    modelHint.set(result.message || t("settings.importedPiConfig"));
  };

  const refresh = async () => {
    if (refreshing()) return;
    refreshing.set(true);
    await s.refreshModels();
    refreshing.set(false);
    modelHint.set(t("settings.modelsReloaded", { n: s.models().length }));
  };

  return (
    <SettingsPage
      title={t("common.model")}
      description={t("settings.models.defaultModelDesc")}
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection title={t("chat.newChatDefaults")} icon="sparkles">
        <SettingRow label={t("settings.defaultModel")} description={t("settings.defaultModelDesc")}>
          <View style={{ width: 272 }}>
            <FormSelect
              value={s.settings().model || "auto"}
              items={modelItems().map((it) => ({ ...it, title: it.value === "auto" ? t("settings.autoModelOption") : it.title, group: it.group === "自动选择" ? t("common.autoSelect") : it.group }))}
              onChange={(v) => void s.saveSettings({ model: v })}
              accessibilityLabel={t("settings.defaultModel")}
              testID="settings-default-model"
              searchable
              searchPlaceholder={t("settings.searchModelsPlaceholder")}
              searchTestID="settings-default-model-search"
            />
          </View>
        </SettingRow>
        <SettingRow label={t("settings.defaultReasoningEffort")} description={t("settings.modelLevelNote")} divided>
          <View style={{ width: 272 }}>
            <FormSelect
              value={s.settings().thinkingLevel || "medium"}
              items={THINKING_LEVEL_OPTIONS.map((o) => ({ ...o, title: isMessageKey(o.title) ? t(o.title) : o.title }))}
              onChange={(v) => void s.saveSettings({ thinkingLevel: v })}
              accessibilityLabel={t("settings.defaultReasoningEffort")}
              testID="settings-thinking-level"
            />
          </View>
        </SettingRow>
      </GroupSection>

      <View class="flex-col gap-2.5">
        <View class="flex-row items-center justify-between gap-2 flex-wrap" style={{ minHeight: 26 }}>
          <View class="flex-row items-center gap-1.5">
            <View class="text-muted-foreground"><Icon name="cpu" size={13} /></View>
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>{t("settings.models.providerSection")}</Text>
          </View>
          <View class="flex-row items-center gap-1.5">
            <Btn variant="pill" onPress={() => void importLegacy()} disabled={importing()} testID="provider-import">
              <Text class="text-[11.5px] text-foreground">{importing() ? t("status.importing") : t("settings.importFromPi")}</Text>
            </Btn>
            <Btn variant="pill" onPress={() => void refresh()} disabled={refreshing()} testID="settings-refresh-models">
              <Icon name="refresh-cw" size={12} />
              <Text class="text-[11.5px] text-foreground">{refreshing() ? t("status.checkingLoading") : t("action.refreshModels")}</Text>
            </Btn>
            <Btn variant="primary" onPress={openAdd} testID="provider-add">
              <Icon name="plus" size={12} />
              <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>{t("settings.addProvider")}</Text>
            </Btn>
          </View>
        </View>
        <View class="flex-col gap-2.5">
          <If when={s.modelConfigError() !== null}>
            <InlineAlert tone="danger" text={t("error.loadModelConfigFailed", { err: s.modelConfigError() || "" })} testID="model-config-error">
              <View class="flex-row items-center gap-2">
                <Btn variant="pill" style={{ height: 26 }} onPress={() => void refresh()} testID="provider-refresh-after-error">
                  <Text class="text-[11.5px] text-foreground">{t("action.reload")}</Text>
                </Btn>
                <Btn variant="pill" style={{ height: 26 }} onPress={() => void s.openPath(s.piDir())} testID="provider-open-pi-dir">
                  <Text class="text-[11.5px] text-foreground">{t("action.openConfigFolder")}</Text>
                </Btn>
              </View>
            </InlineAlert>
          </If>
          <If when={modelHint() !== ""}>
            <Text class="text-[11.5px] text-muted-foreground">{modelHint()}</Text>
          </If>
          <If when={detailError() !== "" && !editorOpen()}>
            <InlineAlert tone="danger" text={detailError()} onDismiss={() => detailError.set("")} />
          </If>

          <View class="flex-row items-start gap-3" style={{ minHeight: 0 }}>
            <View
              class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden"
              style={{ width: 176, flexShrink: 0 }}
            >
              <If when={s.providers().length > 0}>
                <View class="border-b border-border p-1.5 flex-row items-center gap-1">
                  <View class="flex-1" style={{ minWidth: 0 }}>
                    <Input
                      value={providerQuery()}
                      onChange={(e) => providerQuery.set(e.value)}
                      placeholder={t("settings.modelFilterPlaceholderProviders")}
                      accessibilityLabel={t("settings.models.filterProviders")}
                      testID="provider-filter"
                      class="text-[11.5px]"
                      style={{ height: 28 }}
                    />
                  </View>
                  <If when={providerQuery() !== ""}>
                    <Btn variant="icon-sm" onPress={() => providerQuery.set("")} accessibilityLabel={t("action.clearProviderFilter")} testID="provider-filter-clear">
                      <Icon name="x" size={12} />
                    </Btn>
                  </If>
                </View>
              </If>
              <If when={s.providers().length === 0}>
                <View class="p-3">
                  <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 17 }}>{t("settings.models.noProvidersHint")}</Text>
                </View>
              </If>
              <If when={s.providers().length > 0 && filteredProviders().length === 0}>
                <View class="flex-col items-center gap-2 p-3">
                  <Text class="text-[11.5px] text-muted-foreground text-center">{t("settings.noMatchingProviders")}</Text>
                  <Btn variant="pill" onPress={() => providerQuery.set("")} testID="provider-filter-reset">
                    <Text class="text-[11px]">{t("action.clearFilterTitle")}</Text>
                  </Btn>
                </View>
              </If>
              <Each of={filteredProviders()} key={(p) => p.id}>
                {(p, i) => (
                  <ListRow
                    active={resolvedSelectedId() === p().id}
                    divided={i() > 0}
                    onPress={() => selectProvider(p().id)}
                    accessibilityLabel={p().name || p().id}
                    testID={"provider-row-" + p().id}
                  >
                    <View class="flex-row items-center gap-1.5 w-full" style={{ minWidth: 0 }}>
                      <View
                        class="rounded-full"
                        style={{
                          width: 6,
                          height: 6,
                          flexShrink: 0,
                          backgroundColor: p().configured ? token("success") : token("border-strong"),
                        }}
                      />
                      <Text class={"text-[12.5px] flex-1 truncate " + (resolvedSelectedId() === p().id ? "text-accent" : "text-foreground")} style={{ fontWeight: 600 }}>
                        {p().name || p().id}
                      </Text>
                    </View>
                    <Text class="text-[11px] text-muted-foreground">{t("settings.models.modelCount", { count: p().modelCount })} · {p().configured ? t("status.credentialsSet") : t("status.noCredentials")}</Text>
                  </ListRow>
                )}
              </Each>
            </View>

            <View class="flex-1" style={{ minWidth: 0 }}>
              <If when={editorOpen()}>
                <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface px-3.5 py-3">
                  <View class="flex-row items-center justify-between">
                    <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
                      {editingExisting() ? t("settings.models.editProviderTitle", { id: formId() }) : t("settings.addProvider")}
                    </Text>
                    <Btn variant="pill" onPress={() => editorOpen.set(false)} disabled={saving()} testID="provider-cancel">
                      <Text class="text-[11.5px]">{t("action.cancel")}</Text>
                    </Btn>
                  </View>
                  <View class="flex-row gap-2">
                    <View class="flex-1">
                      <Field label="Provider ID">
                        <Input
                          value={formId()}
                          onChange={(e) => formId.set(e.value)}
                          readonly={editingExisting()}
                          placeholder={t("settings.providerIdPlaceholder")}
                          accessibilityLabel="Provider ID"
                          testID="provider-id"
                          style={{ height: 32 }}
                        />
                      </Field>
                    </View>
                    <View class="flex-1">
                      <Field label={t("common.displayNameOptional")}>
                        <Input
                          value={formName()}
                          onChange={(e) => formName.set(e.value)}
                          placeholder={t("settings.models.providerPlaceholder")}
                          accessibilityLabel={t("settings.providerDisplayName")}
                          testID="provider-name"
                          style={{ height: 32 }}
                        />
                      </Field>
                    </View>
                  </View>
                  <Field label="Base URL">
                    <Input
                      value={formBaseUrl()}
                      onChange={(e) => formBaseUrl.set(e.value)}
                      placeholder="https://api.example.com/v1"
                      accessibilityLabel="Base URL"
                      testID="provider-base-url"
                      style={{ height: 32 }}
                    />
                  </Field>
                  <Field label={t("settings.apiType")}>
                    <FormSelect
                      value={formApi()}
                      items={API_OPTIONS.map((o) => ({ ...o, title: isMessageKey(o.title) ? t(o.title) : o.title }))}
                      onChange={(v) => formApi.set(v)}
                      accessibilityLabel={t("settings.apiType")}
                      testID="provider-api"
                    />
                  </Field>
                  <Field label={t("settings.apiKeyLabel")}>
                    <Input
                      type="password"
                      value={formApiKey()}
                      onChange={(e) => formApiKey.set(e.value)}
                      placeholder={providerInfo()?.configured && !editingExisting() ? "" : editingExisting() && providerInfo()?.configured ? t("settings.configuredKeepBlankHint") : t("settings.apiKeyEnvPlaceholder")}
                      accessibilityLabel="API Key"
                      testID="provider-api-key"
                      style={{ height: 32 }}
                    />
                  </Field>
                  <If when={editingExisting() && providerInfo()?.configured}>
                    <Btn variant="pill" active={formClearKey()} onPress={() => formClearKey.set(!formClearKey())} testID="provider-clear-key">
                      <Text class="text-[11.5px]">{formClearKey() ? t("settings.clearKeyOnSave") : t("settings.clearApiKey")}</Text>
                    </Btn>
                  </If>
                  <Field label={t("settings.modelListHint")}>
                    <Textarea
                      value={formModels()}
                      onChange={(e) => formModels.set(e.value)}
                      placeholder={"model-a\nmodel-b | Model B"}
                      accessibilityLabel={t("settings.modelList")}
                      testID="provider-models"
                      style={{ minHeight: 68, maxHeight: 140, paddingVertical: 6 }}
                    />
                  </Field>
                  <If when={formError() !== ""}>
                    <Text class="text-[12px] text-danger" style={{ lineHeight: 17 }}>{formError()}</Text>
                  </If>
                  <View class="flex-row items-center justify-end gap-2">
                    <Btn variant="pill" onPress={() => editorOpen.set(false)} disabled={saving()} testID="provider-cancel-bottom">
                      <Text class="text-[12px]">{t("action.cancel")}</Text>
                    </Btn>
                    <Btn variant="primary" disabled={saving()} onPress={() => void submitProvider()} testID="provider-save">
                      <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                        {saving() ? t("status.savingLabel") : t("action.saveProvider")}
                      </Text>
                    </Btn>
                  </View>
                </View>
              </If>

              <If when={!editorOpen()}>
                <If
                  when={!!providerInfo()}
                  else={
                    <View class="rounded-[10px] border border-border bg-surface p-4">
                      <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
                        {t("settings.configStoredAt")} <Text class="font-mono">~/.forge/pi/</Text>{t("settings.modelsConfigNote")}
                      </Text>
                    </View>
                  }
                >
                  <View class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
                    <View class="flex-row items-center justify-between gap-3 px-3.5 py-3">
                      <View class="flex-1 flex-col gap-1" style={{ minWidth: 0 }}>
                        <View class="flex-row items-center gap-2">
                          <Text class="text-[13.5px] text-foreground" style={{ fontWeight: 600 }}>{providerInfo()!.name || providerInfo()!.id}</Text>
                          <Chip label={providerInfo()!.configured ? t("status.credentialsConfigured") : t("settings.noCredentialsConfigured")} tone={providerInfo()!.configured ? "success" : "warning"} />
                        </View>
                        <Text class="font-mono text-[11.5px] text-muted-foreground">{providerInfo()!.id}</Text>
                      </View>
                      <View class="flex-row items-center gap-2">
                        <Btn variant="pill" onPress={openEdit} testID="provider-edit">
                          <Text class="text-[12px] text-foreground">{t("action.editTitle")}</Text>
                        </Btn>
                        <If when={!confirmDelete()}>
                          <Btn variant="pill" onPress={() => confirmDelete.set(true)} testID="provider-delete">
                            <Text class="text-[12px] text-danger">{t("action.delete")}</Text>
                          </Btn>
                        </If>
                      </View>
                    </View>
                    <View class="flex-col border-t border-border">
                      <View class="flex-row items-center justify-between gap-3 px-3 py-2">
                        <Text class="text-[12px] text-muted-foreground" style={{ width: 68, flexShrink: 0 }}>Base URL</Text>
                        <Text class="font-mono text-[11.5px] text-foreground flex-1 text-right truncate">{providerInfo()!.baseUrl || t("settings.piDefaultEndpoint")}</Text>
                      </View>
                      <View class="flex-row items-center justify-between gap-3 px-3 py-2 border-t border-border">
                        <Text class="text-[12px] text-muted-foreground" style={{ width: 68, flexShrink: 0 }}>{t("settings.apiType")}</Text>
                        <Text class="font-mono text-[11.5px] text-foreground flex-1 text-right truncate">{providerInfo()!.api || "openai-completions"}</Text>
                      </View>
                    </View>
                    <View class="flex-col border-t border-border">
                      <View class="flex-col gap-1.5 px-3 pt-2.5 pb-2">
                        <View class="flex-row items-center justify-between">
                          <Text class="text-[11.5px] text-muted-foreground">
                            {modelQuery().trim() !== ""
                              ? t("settings.models.matchCount", { matched: filteredModels().length, total: providerModels().length })
                              : t("settings.modelsCountHint", { n: providerModels().length })}
                          </Text>
                          <If when={modelQuery() !== ""}>
                            <Btn variant="icon-sm" onPress={() => setModelQuery("")} accessibilityLabel={t("action.clearModelFilter")} testID="provider-model-filter-clear">
                              <Icon name="x" size={12} />
                            </Btn>
                          </If>
                        </View>
                        <Input
                          value={modelQuery()}
                          onChange={(e) => setModelQuery(e.value)}
                          placeholder={t("settings.modelFilterPlaceholderModels")}
                          accessibilityLabel={t("settings.filterProviderModels")}
                          testID="provider-model-filter"
                          class="text-[12px]"
                          style={{ height: 30 }}
                        />
                        <If when={providerModels().length === 0}>
                          <Text class="text-[11.5px] text-muted-foreground" testID="provider-models-empty-hint">
                            {t("settings.models.noModelsHint")}
                          </Text>
                        </If>
                      </View>
                      <If
                        when={visibleRowCount() > 0 || providerModels().length === 0}
                        else={
                          <View class="border-t border-border flex-col items-center gap-2 px-3 py-4">
                            <Text class="text-[11.5px] text-muted-foreground text-center">
                              {t("settings.noMatchingModels", { q: modelQuery().trim() })}
                            </Text>
                            <If when={modelQuery() !== ""}>
                              <Btn variant="pill" onPress={() => setModelQuery("")} testID="provider-model-filter-reset">
                                <Text class="text-[11.5px]">{t("action.clearFilterLabel")}</Text>
                              </Btn>
                            </If>
                          </View>
                        }
                      >
                        <View class="border-t border-border px-1.5 py-1">
                          <Scroll
                            testID="provider-model-list-scroll"
                            style={{ height: modelListHeight() }}
                            fadingEdgeLength={{ end: visibleRowCount() * 34 + 12 > 212 ? 10 : 0 }}
                          >
                            <View class="flex-col gap-[2px]">
                              <If when={showAutoRow()}>
                                <Btn
                                  variant="item"
                                  style={{ height: 32 }}
                                  active={s.settings().model === "auto" || s.settings().model === ""}
                                  onPress={() => void setDefaultModel("auto", "Auto")}
                                  accessibilityLabel={t("settings.setAutoDefaultModel")}
                                  testID="provider-model-use-auto"
                                >
                                  <Text class="font-mono text-[12px] flex-1 truncate text-foreground">auto</Text>
                                  <Text class="text-[11px] text-muted-foreground" style={{ flexShrink: 0 }}>{t("settings.models.autoRouted")}</Text>
                                  <If
                                    when={s.settings().model === "auto" || s.settings().model === ""}
                                    else={
                                      <Text class="text-[11px] text-muted-foreground" style={{ flexShrink: 0 }}>{t("action.setAsDefault")}</Text>
                                    }
                                  >
                                    <Chip label={t("common.currentDefault")} tone="accent" />
                                  </If>
                                </Btn>
                              </If>
                              <Each of={filteredModels()} key={(m) => m.id}>
                                {(m) => (
                                  <Btn
                                    variant="item"
                                    style={{ height: 32 }}
                                    active={s.settings().model === modelValue(m())}
                                    onPress={() => void setDefaultModel(modelValue(m()), `${m().provider}/${m().id}`)}
                                    accessibilityLabel={t("action.setDefaultModel", { id: m().id })}
                                    testID={"provider-model-use-" + m().id}
                                  >
                                    <Text class={"font-mono text-[12px] truncate " + (s.settings().model === modelValue(m()) ? "text-accent flex-1" : "text-foreground flex-1")} style={{ minWidth: 0 }}>
                                      {m().id}
                                    </Text>
                                    <If when={!!m().name && m().name !== m().id}>
                                      <Text class="text-[11px] text-muted-foreground truncate" style={{ maxWidth: 170, flexShrink: 1 }}>{m().name}</Text>
                                    </If>
                                    <If
                                      when={s.settings().model === modelValue(m())}
                                      else={
                                        <Text class="text-[11px] text-muted-foreground" style={{ flexShrink: 0 }}>{t("action.setAsDefault")}</Text>
                                      }
                                    >
                                      <Chip label={t("common.currentDefault")} tone="accent" />
                                    </If>
                                  </Btn>
                                )}
                              </Each>
                            </View>
                          </Scroll>
                        </View>
                      </If>
                    </View>
                    <If when={confirmDelete()}>
                      <View class="border-t border-border px-3 py-2.5">
                        <InlineConfirm
                          prompt={t("settings.deleteProviderConfirm", { id: providerInfo()!.id })}
                          confirmLabel={t("action.confirmDelete")}
                          busy={deleting()}
                          onCancel={() => confirmDelete.set(false)}
                          onConfirm={() => void removeProvider()}
                          testIDPrefix="provider-delete"
                        />
                      </View>
                    </If>
                  </View>
                </If>
              </If>
            </View>
          </View>
        </View>
      </View>
    </SettingsPage>
  );
}
