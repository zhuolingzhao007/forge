import { signal } from "nsh";
import type { Signal } from "nsh";

export type SettingsTab = "general" | "models" | "data";

/** Unsaved edits shared by the settings tabs; committed only on 保存. */
export type SettingsDraft = {
  provider: Signal<string>;
  defaultModel: Signal<string>;
  thinkingLevel: Signal<string>;
  sandboxTier: Signal<string>;
  contextMode: Signal<boolean>;
  shortcutHints: Signal<boolean>;
  theme: Signal<string>;
  openErr: Signal<string>;
  refreshing: Signal<boolean>;
  modelHint: Signal<string>;
};

export function createSettingsDraft(): SettingsDraft {
  return {
    provider: signal(""),
    defaultModel: signal("auto"),
    thinkingLevel: signal("medium"),
    sandboxTier: signal("workspace"),
    contextMode: signal(false),
    shortcutHints: signal(false),
    theme: signal("light"),
    openErr: signal(""),
    refreshing: signal(false),
    modelHint: signal(""),
  };
}
