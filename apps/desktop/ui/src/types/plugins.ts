export type PluginToolInfo = {
  name: string;
  description: string;
  readonly: boolean;
  requiresExec: boolean;
};

export type PluginIsolationInfo = {
  mode: string;
  protocol: string;
  aliases: string[];
  priority: number;
  available: boolean;
};

export type PluginInfo = {
  id: string;
  name: string;
  version: string;
  description: string;
  category: string;
  enabled: boolean;
  defaultEnabled: boolean;
  source: "builtin" | "user";
  tools: PluginToolInfo[];
  isolation: PluginIsolationInfo | null;
};
