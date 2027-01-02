import type { StoreCore } from "./core";
import { allowedSettingsSections, allowsNavPage, allowsTeamExecution, normalizeScope } from "../lib/scope";

/** Applies scope-change fallbacks: hidden nav/settings pages and team execution mode. */
export function applyScopeSideEffects(core: StoreCore, scopeValue: unknown): void {
  const scope = normalizeScope(scopeValue);
  if (!allowsNavPage(scope, core.nav())) core.nav.set("chat");
  if (!allowedSettingsSections(scope).includes(core.settingsSection())) core.settingsSection.set("general");
  if (!allowsTeamExecution(scope) && core.executionMode() === "team") core.executionMode.set("auto");
}
