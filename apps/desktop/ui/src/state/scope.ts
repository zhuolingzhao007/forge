import type { StoreCore } from "./core";
import { allowedSettingsSections, allowsNavPage, allowsTeamExecution, normalizeScope } from "../lib/scope";

type ScopeContext = Pick<StoreCore,
  "nav" | "settingsSection" | "executionMode" |
  "navigate" | "selectSettingsSection" | "setExecutionMode"
>;

/** Applies scope-change fallbacks: hidden nav/settings pages and team execution mode. */
export function applyScopeSideEffects(core: ScopeContext, scopeValue: unknown): void {
  const scope = normalizeScope(scopeValue);
  if (!allowsNavPage(scope, core.nav())) core.navigate("chat");
  if (!allowedSettingsSections(scope).includes(core.settingsSection())) core.selectSettingsSection("general");
  if (!allowsTeamExecution(scope) && core.executionMode() === "team") core.setExecutionMode("auto");
}
