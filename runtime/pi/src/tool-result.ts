/** UI-only bulky metadata fields already present in `text` or `details`; never echo back to the model. */
const MODEL_HIDDEN_METADATA_KEYS = new Set(["diff", "stdout", "stderr"]);

/** Pi shows `details` only to the UI; the model needs promised values (hashes, counts) in the text content. */
export function formatToolResultContent(text: string, metadata: unknown): string {
  if (!metadata || typeof metadata !== "object" || Array.isArray(metadata)) return text;
  const filtered: Record<string, unknown> = {};
  for (const [key, value] of Object.entries(metadata as Record<string, unknown>)) {
    if (!MODEL_HIDDEN_METADATA_KEYS.has(key)) {
      filtered[key] = value;
    }
  }
  if (Object.keys(filtered).length === 0) return text;
  return `${text}\n\n[metadata] ${JSON.stringify(filtered)}`;
}
