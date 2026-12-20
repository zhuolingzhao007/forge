/** Pi shows `details` only to the UI; the model needs promised values (hashes, counts) in the text content. */
export function formatToolResultContent(text: string, metadata: unknown): string {
  if (!metadata || typeof metadata !== "object" || Array.isArray(metadata)) return text;
  if (Object.keys(metadata as Record<string, unknown>).length === 0) return text;
  return `${text}\n\n[metadata] ${JSON.stringify(metadata)}`;
}
