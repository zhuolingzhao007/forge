import { signal, Text, View } from "nsh";
import { Input } from "nsh/base";
import { Icon } from "ui-native";
import { modelValue } from "../../lib/models";
import { THINKING_LEVEL_OPTIONS } from "../../lib/options";
import type { AppState } from "../../store";
import { Btn, Chip, Field, FormSelect, inputClass } from "../../ui/primitives";
import type { SettingsDraft } from "./draft";
import { Divider, InfoBox, Section } from "./parts";

const API_OPTIONS = [
  { value: "openai-completions", title: "OpenAI Completions（兼容，默认）" },
  { value: "openai-responses", title: "OpenAI Responses" },
  { value: "anthropic-messages", title: "Anthropic Messages" },
  { value: "google-generative-ai", title: "Google Generative AI" },
  { value: "mistral-conversations", title: "Mistral Conversations" },
  { value: "azure-openai-responses", title: "Azure OpenAI Responses" },
  { value: "bedrock-converse-stream", title: "Bedrock Converse Stream" },
  { value: "google-vertex", title: "Google Vertex" },
];

export function ModelsTab(props: { s: AppState; draft: SettingsDraft }) {
  const s = props.s;
  const d = props.draft;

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
  const saving = signal(false);
  const deleting = signal(false);
  const importing = signal(false);

  const providerItems = () => {
    const list = s.providers();
    if (list.length > 0) {
      return list.map((p) => {
        const detail = p.baseUrl ? p.baseUrl : p.name && p.name !== p.id ? p.name : "";
        return { value: p.id, title: detail ? `${p.id}（${detail}）` : p.id };
      });
    }
    const ids: string[] = [];
    for (const m of s.models()) if (!ids.includes(m.provider)) ids.push(m.provider);
    return ids.map((id) => ({ value: id, title: id }));
  };

  const modelItems = () => {
    const prov = d.provider();
    const filtered = s.models().filter((m) => !prov || m.provider === prov);
    return [
      { value: "auto", title: "Auto（首个可用）" },
      ...filtered.map((m) => ({ value: modelValue(m), title: `${m.provider}/${m.id}` })),
    ];
  };

  const changeProvider = (value: string) => {
    d.provider.set(value);
    const cur = d.defaultModel();
    if (cur !== "auto" && !cur.startsWith(value + "::")) {
      const first = s.models().find((m) => m.provider === value);
      d.defaultModel.set(first ? modelValue(first) : "auto");
    }
  };

  const providerInfo = () => s.providers().find((p) => p.id === d.provider());
  const authHint = () => {
    const info = providerInfo();
    if (!info) return "这是自定义/旧配置：保存 Provider 时会同时写入 Forge 数据目录下的 models.json 与 auth.json。";
    if (info.configured) return `已检测到 ${info.id} 的调用凭据（auth.json / 环境变量 / 命令引用）`;
    return "未检测到该 Provider 凭据：可在编辑窗口填写 API Key（可选，支持留空沿用 Pi 配置）";
  };

  const resetForm = () => {
    formError.set("");
    formApiKey.set("");
    formClearKey.set(false);
  };

  const openAdd = () => {
    resetForm();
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
      formError.set("请先选择要编辑的 Provider，或点击新增 Provider");
      return;
    }
    resetForm();
    editingExisting.set(true);
    formId.set(info.id);
    formName.set(info.name && info.name !== info.id ? info.name : "");
    formBaseUrl.set(info.baseUrl || "");
    formApi.set(info.api || "openai-completions");
    formModels.set(
      s
        .models()
        .filter((m) => m.provider === info.id)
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
    if (!id) return formError.set("请填写 Provider ID");
    if (!baseUrl.startsWith("https://") && !baseUrl.startsWith("http://")) {
      return formError.set("Base URL 须以 http:// 或 https:// 开头");
    }
    if (models.length === 0) return formError.set("请至少填写一个模型 ID（每行一个）");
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
      formError.set(result.error || "保存 Provider 失败");
      return;
    }
    editorOpen.set(false);
    formApiKey.set("");
    formClearKey.set(false);
    d.provider.set(id);
    const cur = d.defaultModel();
    if (cur === "auto" || !cur.startsWith(id + "::")) {
      const first = s.models().find((m) => m.provider === id);
      if (first) d.defaultModel.set(modelValue(first));
    }
    d.modelHint.set(result.message || `已保存 Provider ${id}`);
  };

  const removeProvider = async () => {
    const id = d.provider();
    if (!id || deleting()) return;
    deleting.set(true);
    formError.set("");
    const result = await s.deleteProvider(id);
    deleting.set(false);
    if (!result.ok) {
      formError.set(result.error || "删除 Provider 失败");
      return;
    }
    editorOpen.set(false);
    if (d.defaultModel().startsWith(id + "::")) d.defaultModel.set("auto");
    const first = s.providers()[0];
    d.provider.set(first ? first.id : "");
    d.modelHint.set(result.message || `已删除 Provider ${id}`);
  };

  const importLegacy = async () => {
    if (importing()) return;
    importing.set(true);
    formError.set("");
    const result = await s.importLegacyProviders();
    importing.set(false);
    if (!result.ok) {
      formError.set(result.error || "导入旧 Pi 配置失败");
      return;
    }
    const first = s.providers()[0];
    if (first && !providerInfo()) d.provider.set(first.id);
    d.modelHint.set(result.message || "已从 ~/.pi/agent 导入 Provider");
  };

  const refresh = async () => {
    if (d.refreshing()) return;
    d.refreshing.set(true);
    d.modelHint.set("");
    await s.refreshModels();
    d.refreshing.set(false);
    d.modelHint.set(`已重新读取 ${s.models().length} 个模型`);
  };

  return (
    <View class="flex-col gap-4">
      <Section title="模型供应商 Provider" description="支持任意 OpenAI 兼容或 Pi 支持的 API 端点；配置保存在 Forge 数据目录，不写入项目仓库。">
        <Field label="当前供应商">
          <FormSelect
            value={d.provider()}
            items={providerItems()}
            onChange={changeProvider}
            accessibilityLabel="模型供应商 Provider"
            testID="settings-provider"
          />
        </Field>
        <View class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
          <View class="flex-row items-center gap-1.5">
            <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
              {providerInfo()?.name || d.provider() || "未选择"}
            </Text>
            <If when={!!providerInfo()}>
              <Chip
                label={providerInfo()!.configured ? "已检测到凭据" : "未检测到凭据"}
                tone={providerInfo()!.configured ? "success" : "default"}
              />
              <View class="flex-1" />
              <Chip label={`${providerInfo()!.modelCount} 个模型`} />
            </If>
          </View>
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[11.5px] text-muted-foreground">Base URL</Text>
            <Text class="font-mono text-[11.5px] text-foreground flex-1 text-right truncate">
              {providerInfo()?.baseUrl || "使用 Pi 默认地址"}
            </Text>
          </View>
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[11.5px] text-muted-foreground">API 类型</Text>
            <Text class="font-mono text-[11.5px] text-muted-foreground flex-1 text-right truncate">
              {providerInfo()?.api || "openai-completions"}
            </Text>
          </View>
          <View class="flex-row items-center justify-between gap-2">
            <Text class="text-[11.5px] text-muted-foreground">配置目录</Text>
            <Text class="font-mono text-[11.5px] text-muted-foreground flex-1 text-right truncate">
              {(s.piDir() || "~/.forge/pi") + "/models.json"}
            </Text>
          </View>
        </View>
        <If when={s.modelConfigError() !== null}>
          <View class="flex-col gap-1 rounded-[10px] border border-border bg-surface-2 px-3 py-2.5">
            <Text class="text-[12px] text-danger" style={{ fontWeight: 550 }}>模型配置读取失败</Text>
            <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>{s.modelConfigError() || ""}</Text>
            <Text class="text-[11px] text-faint" style={{ lineHeight: 16 }}>
              可修复或删除 {(s.piDir() || "~/.forge/pi") + "/models.json"} 后点击刷新；也可以从 {s.legacyPiDir() || "~/.pi/agent"} 合并导入缺失的 Provider。
            </Text>
          </View>
        </If>
        <View class="flex-row items-center gap-2 flex-wrap">
          <Btn variant="primary" disabled={saving() || deleting()} onPress={() => openAdd()} testID="provider-add">
            <Icon name="plus" size={12} />
            <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>新增 Provider</Text>
          </Btn>
          <Btn variant="pill" disabled={!providerInfo() || saving()} onPress={() => openEdit()} testID="provider-edit">
            <Text class="text-[12px]">编辑当前</Text>
          </Btn>
          <Btn variant="pill" disabled={!providerInfo() || deleting()} onPress={() => void removeProvider()} testID="provider-delete">
            <Text class="text-[12px] text-danger">{deleting() ? "删除中…" : "删除当前"}</Text>
          </Btn>
          <Btn variant="pill" disabled={importing()} onPress={() => void importLegacy()} testID="provider-import">
            <Text class="text-[12px]">{importing() ? "导入中…" : "从 Pi 配置合并导入"}</Text>
          </Btn>
          <Btn variant="pill" disabled={d.refreshing()} onPress={() => void refresh()} testID="settings-refresh-models">
            <If when={d.refreshing()} else={<Icon name="refresh-cw" size={12} />}>
              <View class="animate-spin">
                <Icon name="loader-circle" size={12} />
              </View>
            </If>
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
              {d.refreshing() ? "读取中…" : "刷新模型"}
            </Text>
          </Btn>
        </View>

        <If when={editorOpen()}>
          <View class="flex-col gap-2.5 rounded-[10px] border border-border bg-surface-2 px-3 py-3">
            <View class="flex-row items-center gap-2">
              <Text class="text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
                {editingExisting() ? `编辑 Provider：${formId()}` : "新增自定义 Provider"}
              </Text>
              <View class="flex-1" />
              <Btn variant="pill" onPress={() => editorOpen.set(false)} testID="provider-cancel">
                <Text class="text-[12px]">取消</Text>
              </Btn>
            </View>
            <View class="flex-row gap-2">
              <View class="flex-1">
                <Field label="Provider ID">
                  <Input
                    value={formId()}
                    onChange={(e) => formId.set(e.value)}
                    readonly={editingExisting()}
                    placeholder="例如 my-provider（字母、数字、. _ -）"
                    accessibilityLabel="Provider ID"
                    testID="provider-id"
                    class={inputClass}
                    style={{ height: 34 }}
                  />
                </Field>
              </View>
              <View class="flex-1">
                <Field label="显示名称（可选）">
                  <Input
                    value={formName()}
                    onChange={(e) => formName.set(e.value)}
                    placeholder="例如 My Provider"
                    accessibilityLabel="Provider 显示名称"
                    testID="provider-name"
                    class={inputClass}
                    style={{ height: 34 }}
                  />
                </Field>
              </View>
            </View>
            <Field label="Base URL">
              <Input
                value={formBaseUrl()}
                onChange={(e) => formBaseUrl.set(e.value)}
                placeholder="https://api.example.com/v1 或 http://127.0.0.1:1234/v1"
                accessibilityLabel="Base URL"
                testID="provider-base-url"
                class={inputClass}
                style={{ height: 34 }}
              />
            </Field>
            <Field label="API 类型">
              <FormSelect
                value={formApi()}
                items={API_OPTIONS}
                onChange={(v) => formApi.set(v)}
                accessibilityLabel="API 类型"
                testID="provider-api"
              />
            </Field>
            <Field label={editingExisting() ? "API Key（留空保留现有；默认存 auth.json）" : "API Key（可选，默认存 auth.json）"}>
              <Input
                value={formApiKey()}
                onChange={(e) => formApiKey.set(e.value)}
                masked
                placeholder={providerInfo()?.configured ? "已配置，留空保持不变" : "sk-... / 留空则使用环境变量或命令引用"}
                accessibilityLabel="API Key"
                testID="provider-api-key"
                class={inputClass}
                style={{ height: 34 }}
              />
            </Field>
            <If when={editingExisting() && providerInfo()?.configured}>
              <View class="flex-row items-center gap-2">
                <Btn variant="pill" active={formClearKey()} onPress={() => formClearKey.set(!formClearKey())} testID="provider-clear-key">
                  <Text class="text-[11.5px]">{formClearKey() ? "保存时将清除已存密钥" : "清除已存密钥"}</Text>
                </Btn>
                <Text class="text-[11px] text-faint">清除后该 Provider 会变为未配置凭据</Text>
              </View>
            </If>
            <Field label="模型列表（每行一个 ID，可用 `id | 名称`）">
              <Input
                value={formModels()}
                onChange={(e) => formModels.set(e.value)}
                placeholder={"model-a\nmodel-b | Model B"}
                accessibilityLabel="模型列表"
                testID="provider-models"
                multiline
                class={inputClass}
                style={{ minHeight: 76, maxHeight: 160, paddingVertical: 8 }}
              />
            </Field>
            <If when={formError() !== ""}>
              <Text class="text-[11.5px] text-danger" style={{ lineHeight: 17 }}>{formError()}</Text>
            </If>
            <View class="flex-row items-center justify-end gap-2">
              <Btn variant="primary" disabled={saving()} onPress={() => void submitProvider()} testID="provider-save">
                <Text class="text-[12px] text-primary-foreground" style={{ fontWeight: 550 }}>
                  {saving() ? "保存中…" : "保存 Provider"}
                </Text>
              </Btn>
            </View>
          </View>
        </If>
        <If when={!editorOpen() && formError() !== ""}>
          <Text class="text-[11.5px] text-danger" style={{ lineHeight: 17 }}>{formError()}</Text>
        </If>
        <If when={d.modelHint() !== ""}>
          <Text class="text-[11.5px] text-muted-foreground">{d.modelHint()}</Text>
        </If>
      </Section>
      <Divider />
      <Section title="默认模型" description="新对话和新团队任务默认使用这里的模型与思考程度；当前对话可在输入框底部单独切换。">
        <Field label="模型">
          <FormSelect
            value={d.defaultModel()}
            items={modelItems()}
            onChange={(v) => d.defaultModel.set(v)}
            accessibilityLabel="默认模型"
            testID="settings-default-model"
          />
        </Field>
        <Field label="思考程度（Reasoning Effort）">
          <FormSelect
            value={d.thinkingLevel()}
            items={THINKING_LEVEL_OPTIONS}
            onChange={(v) => d.thinkingLevel.set(v)}
            accessibilityLabel="思考程度"
            testID="settings-thinking-level"
          />
        </Field>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {authHint()}
          </Text>
        </InfoBox>
        <InfoBox>
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            默认是「中（medium）」（Pi SDK 默认值），作为新对话与团队任务的默认值；当前对话可在输入框底部单独切换，不会改写这里。模型不支持所选档位时由 Pi 按模型能力自动调整到可用档位（例如只声明 low / high / off 的模型，中会落到高）。
          </Text>
        </InfoBox>
      </Section>
    </View>
  );
}
