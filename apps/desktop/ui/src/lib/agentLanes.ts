/** Converts an agent id into a stable DOM/testID segment safe for selectors. */
export function agentDomId(id: string): string {
  return id.replace(/[^A-Za-z0-9_-]+/g, "_") || "agent";
}
