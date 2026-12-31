import type { ModelInfo, ProviderInfo } from "../types";
import { t } from "../i18n";

/** Stable option value for a model: `provider::id`. */
export function modelValue(m: ModelInfo): string {
  return m.provider + "::" + m.id;
}

/** Parses a remembered model selection; `null` means Auto. */
export function parseModelValue(value: string | null | undefined): { provider: string; id: string } | null {
  if (!value || value === "auto") return null;
  const idx = value.indexOf("::");
  if (idx <= 0) return null;
  return { provider: value.slice(0, idx), id: value.slice(idx + 2) };
}

export function findModel(models: ModelInfo[], value: string): ModelInfo | undefined {
  return models.find((m) => modelValue(m) === value);
}

/** Which provider the settings dialog should show for the current model. */
export function resolveProviderId(value: string, providers: ProviderInfo[]): string {
  const current = parseModelValue(value)?.provider || "";
  if (current && (providers.length === 0 || providers.some((p) => p.id === current))) {
    return current;
  }
  return providers.length > 0 ? providers[0].id : "";
}

/** Case-insensitive AND match on whitespace-separated tokens against model id or display name. */
export function matchesModelQuery(id: string, name: string | undefined, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  const haystack = `${id} ${name || ""}`.toLowerCase();
  return q.split(/\s+/).every((token) => haystack.includes(token));
}

export function filterModelsByQuery<T extends { id: string; name?: string }>(
  models: readonly T[],
  query: string,
): T[] {
  const q = query.trim();
  if (!q) return [...models];
  return models.filter((m) => matchesModelQuery(m.id, m.name, q));
}

/** Filters providers by id/name, or by a model they host when `modelsOf` is supplied. */
export function filterProvidersByQuery<T extends { id: string; name?: string }>(
  providers: readonly T[],
  query: string,
  modelsOf?: (provider: T) => readonly { id: string; name?: string }[],
): T[] {
  const q = query.trim();
  if (!q) return [...providers];
  const tokens = q.toLowerCase().split(/\s+/);
  return providers.filter((p) => {
    const own = `${p.id} ${p.name || ""}`.toLowerCase();
    if (tokens.every((token) => own.includes(token))) return true;
    if (!modelsOf) return false;
    return modelsOf(p).some((m) => matchesModelQuery(m.id, m.name, q));
  });
}

/** Select items for default-model picker: Auto first, then provider-grouped models. */
export function buildDefaultModelSelectItems(
  providers: readonly { id: string; name?: string }[],
  models: readonly ModelInfo[],
): { value: string; title: string; group: string }[] {
  const items: { value: string; title: string; group: string }[] = [
    { value: "auto", title: t("settings.autoModelOption"), group: t("common.autoSelect") },
  ];
  const emitted = new Set<string>();
  const appendProvider = (pid: string, label: string) => {
    for (const m of models) {
      if (m.provider !== pid) continue;
      const key = modelValue(m);
      if (emitted.has(key)) continue;
      emitted.add(key);
      items.push({ value: key, title: `${m.provider}/${m.id}`, group: label });
    }
  };
  for (const p of providers) appendProvider(p.id, p.name && p.name !== p.id ? `${p.name}（${p.id}）` : p.id);
  const extra = new Set<string>();
  for (const m of models) if (!providers.some((p) => p.id === m.provider)) extra.add(m.provider);
  for (const pid of extra) appendProvider(pid, pid);
  return items;
}
