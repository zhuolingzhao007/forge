import { signal } from "nsh";
import { api } from "../api";
import type { PluginInfo, PluginIsolationInfo, PluginSettingInfo, PluginToolInfo } from "../types";

function normalizePlugins(raw: unknown): PluginInfo[] {
  if (!Array.isArray(raw)) return [];
  const out: PluginInfo[] = [];
  for (const item of raw) {
    if (typeof item !== "object" || item === null) continue;
    const id = "id" in item && typeof item.id === "string" ? item.id : "";
    if (!id) continue;
    const name = "name" in item && typeof item.name === "string" && item.name ? item.name : id;
    const rawTools = "tools" in item && Array.isArray(item.tools) ? item.tools : [];
    const tools: PluginToolInfo[] = [];
    for (const tool of rawTools) {
      if (typeof tool !== "object" || tool === null) continue;
      const toolName = "name" in tool && typeof tool.name === "string" ? tool.name : "";
      if (!toolName) continue;
      tools.push({
        name: toolName,
        description: "description" in tool && typeof tool.description === "string" ? tool.description : "",
        readonly: "readonly" in tool && tool.readonly === true,
        requiresExec: "requiresExec" in tool && tool.requiresExec === true,
      });
    }
    let isolation: PluginIsolationInfo | null = null;
    if ("isolation" in item && typeof item.isolation === "object" && item.isolation !== null) {
      const rawIso = item.isolation;
      const mode = "mode" in rawIso && typeof rawIso.mode === "string" ? rawIso.mode : "";
      if (mode) {
        isolation = {
          mode,
          protocol: "protocol" in rawIso && typeof rawIso.protocol === "string" ? rawIso.protocol : "",
          aliases: "aliases" in rawIso && Array.isArray(rawIso.aliases)
            ? rawIso.aliases.filter((alias: unknown): alias is string => typeof alias === "string")
            : [],
          priority: "priority" in rawIso && typeof rawIso.priority === "number" ? rawIso.priority : 0,
          available: "available" in rawIso && rawIso.available === true,
        };
      }
    }
    const permissions =
      "permissions" in item && Array.isArray(item.permissions)
        ? item.permissions.filter((permission: unknown): permission is string => typeof permission === "string")
        : [];
    const settings: PluginSettingInfo[] = [];
    if ("settings" in item && Array.isArray(item.settings)) {
      for (const rawSetting of item.settings) {
        if (typeof rawSetting !== "object" || rawSetting === null) continue;
        const key = "key" in rawSetting && typeof rawSetting.key === "string" ? rawSetting.key : "";
        if (!key) continue;
        const options =
          "options" in rawSetting && Array.isArray(rawSetting.options)
            ? rawSetting.options.filter((option: unknown): option is string => typeof option === "string")
            : [];
        settings.push({
          key,
          label:
            "label" in rawSetting && typeof rawSetting.label === "string" && rawSetting.label
              ? rawSetting.label
              : key,
          description:
            "description" in rawSetting && typeof rawSetting.description === "string"
              ? rawSetting.description
              : "",
          kind: "kind" in rawSetting && typeof rawSetting.kind === "string" ? rawSetting.kind : "",
          default: "default" in rawSetting ? rawSetting.default : null,
          options,
          secret: "secret" in rawSetting && rawSetting.secret === true,
        });
      }
    }
    const rawConfig =
      "config" in item &&
      typeof item.config === "object" &&
      item.config !== null &&
      !Array.isArray(item.config)
        ? item.config
        : {};
    out.push({
      id,
      name,
      version: "version" in item && typeof item.version === "string" ? item.version : "",
      description: "description" in item && typeof item.description === "string" ? item.description : "",
      category: "category" in item && typeof item.category === "string" ? item.category : "",
      enabled: "enabled" in item && item.enabled === true,
      defaultEnabled: "defaultEnabled" in item && item.defaultEnabled === true,
      source: "source" in item && item.source === "user" ? "user" : "builtin",
      tools,
      isolation,
      runtime:
        "runtime" in item && typeof item.runtime === "string"
          ? item.runtime === "process"
            ? "process"
            : "builtin"
          : undefined,
      permissions,
      compatible: !("compatible" in item && item.compatible === false),
      incompatibleReason:
        "incompatibleReason" in item && typeof item.incompatibleReason === "string"
          ? item.incompatibleReason
          : null,
      settings,
      config: { ...(rawConfig as Record<string, unknown>) },
    });
  }
  return out;
}

export function createPluginStore(onContextModeChange: (enabled: boolean) => void) {
  const plugins = signal<PluginInfo[]>([]);
  const pluginsBusy = signal(false);
  const pluginsError = signal("");
  let loadInFlight = false;
  const pending = new Set<string>();
  const syncBusy = () => pluginsBusy.set(loadInFlight || pending.size > 0);

  const loadPlugins = async (): Promise<void> => {
    loadInFlight = true;
    syncBusy();
    try {
      const res = await api("/plugins");
      plugins.set(normalizePlugins(res?.plugins));
      pluginsError.set("");
    } catch (err) {
      plugins.set([]);
      pluginsError.set(String(err));
    } finally {
      loadInFlight = false;
      syncBusy();
    }
  };

  const setPluginEnabled = async (id: string, enabled: boolean): Promise<boolean> => {
    if (!id || pending.has(id)) return false;
    pending.add(id);
    syncBusy();
    pluginsError.set("");
    const previous = plugins();
    plugins.set(previous.map((plugin) => (plugin.id === id ? { ...plugin, enabled } : plugin)));
    try {
      const res = await api("/plugins/set", { id, enabled });
      const next = normalizePlugins(res?.plugins);
      plugins.set(next);
      if (id === "context-mode") {
        const actual = next.find((plugin) => plugin.id === "context-mode")?.enabled ?? enabled;
        onContextModeChange(actual);
      }
      return true;
    } catch (err) {
      plugins.set(previous);
      pluginsError.set(String(err));
      return false;
    } finally {
      pending.delete(id);
      syncBusy();
    }
  };

  const setPluginConfig = async (
    id: string,
    key: string,
    value: unknown,
  ): Promise<boolean> => {
    const pendingKey = `${id}:${key}`;
    if (!id || !key || pending.has(pendingKey)) return false;
    pending.add(pendingKey);
    syncBusy();
    pluginsError.set("");
    const previous = plugins();
    plugins.set(
      previous.map((plugin) =>
        plugin.id === id ? { ...plugin, config: { ...(plugin.config ?? {}), [key]: value } } : plugin,
      ),
    );
    try {
      const res = await api("/plugins/config", { id, key, value });
      plugins.set(normalizePlugins(res?.plugins));
      return true;
    } catch (err) {
      plugins.set(previous);
      pluginsError.set(String(err));
      return false;
    } finally {
      pending.delete(pendingKey);
      syncBusy();
    }
  };

  return { plugins, pluginsBusy, pluginsError, loadPlugins, setPluginEnabled, setPluginConfig };
}
