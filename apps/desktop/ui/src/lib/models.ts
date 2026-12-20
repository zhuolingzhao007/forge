import type { ModelInfo, ProviderInfo } from "../types";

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
