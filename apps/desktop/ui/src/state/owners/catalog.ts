import { signal } from "nsh";
import type { ModelInfo, Project, ProviderInfo, RunRow, UiSettings } from "../../types";
import { createStateCommands, toPublicState } from "../publicState";

export const DEFAULT_SETTINGS: UiSettings = {
  model: "auto",
  projectId: null,
  scope: "minimal",
  theme: null,
  codeTheme: "default",
  language: "zh",
  contextMode: false,
  showShortcutHints: false,
  thinkingLevel: "medium",
  sandboxTier: "workspace",
  defaultApprovalPolicy: "allow",
  defaultMaxAgents: 3,
  missionConfirmMode: "auto",
  onboardingDone: true,
  autoEvolve: true,
};

/** Projects, model catalogue and persisted UI preferences. */
export function createCatalogState() {
  const projects = signal<Project[]>([]);
  const runs = signal<RunRow[]>([]);
  const models = signal<ModelInfo[]>([]);
  const providers = signal<ProviderInfo[]>([]);
  const settings = signal<UiSettings>(DEFAULT_SETTINGS);
  const project = signal<Project | null>(null);
  const dataDir = signal("");
  const appVersion = signal("");
  const piDir = signal("");
  const legacyPiDir = signal("");
  const modelConfigError = signal<string | null>(null);
  const backendOk = signal(true);
  const state = {
    projects, runs, models, providers, settings, project, dataDir, appVersion, piDir, legacyPiDir,
    modelConfigError, backendOk,
  };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type CatalogState = ReturnType<typeof createCatalogState>;
