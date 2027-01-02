/** Product scope stages: minimal end-to-end loop, then team, then full R&D surface. */
import type { ScopeStage } from "../types";

export const SCOPE_STAGES: readonly ScopeStage[] = ["minimal", "team", "full"];
export const DEFAULT_SCOPE: ScopeStage = "minimal";

export function normalizeScope(value: unknown): ScopeStage {
  return value === "team" || value === "full" ? value : "minimal";
}

export function scopeLabelKey(scope: unknown): "settings.scopeMinimal" | "settings.scopeTeam" | "settings.scopeFull" {
  const s = normalizeScope(scope);
  return s === "full" ? "settings.scopeFull" : s === "team" ? "settings.scopeTeam" : "settings.scopeMinimal";
}

const NAV_BY_SCOPE: Record<ScopeStage, readonly string[]> = {
  minimal: ["chat"],
  team: ["chat", "team", "git", "graph"],
  full: ["chat", "team", "git", "graph"],
};

export function allowedNavIds(scope: unknown): readonly string[] {
  return NAV_BY_SCOPE[normalizeScope(scope)];
}

export function allowsNavPage(scope: unknown, id: string): boolean {
  return id === "runs" || allowedNavIds(scope).includes(id);
}

const SETTINGS_BY_SCOPE: Record<ScopeStage, readonly string[]> = {
  minimal: ["general", "models", "permissions", "context", "data"],
  team: ["general", "models", "permissions", "team", "mcp", "skills", "memory", "context", "data"],
  full: [
    "general", "models", "permissions", "team", "mcp", "skills", "memory", "context",
    "evolution", "lab", "fabric", "cost", "data",
  ],
};

export function allowedSettingsSections(scope: unknown): readonly string[] {
  return SETTINGS_BY_SCOPE[normalizeScope(scope)];
}

export function allowsTeamExecution(scope: unknown): boolean {
  return normalizeScope(scope) !== "minimal";
}
