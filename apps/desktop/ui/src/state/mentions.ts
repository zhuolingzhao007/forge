import { signal } from "nsh";
import { api } from "../api";
import type { MentionResults } from "../types";

/** Debounced @file / @symbol autocomplete results for the composer. */
export function createMentions() {
  const mentionResults = signal<MentionResults>({ query: "", files: [], symbols: [] });
  let timer: number | undefined;
  let seq = 0;

  const searchMentions = (workspace: string, query: string): void => {
    if (timer !== undefined) clearTimeout(timer);
    if (!workspace) {
      mentionResults.set({ query, files: [], symbols: [] });
      return;
    }
    timer = setTimeout(async () => {
      const my = ++seq;
      try {
        const res = await api("/mentions", { workspace, query });
        if (my !== seq) return;
        mentionResults.set({
          query,
          files: (res.files || []) as MentionResults["files"],
          symbols: (res.symbols || []) as MentionResults["symbols"],
        });
      } catch {
        if (my === seq) mentionResults.set({ query, files: [], symbols: [] });
      }
    }, 120);
  };

  const clearMentions = (): void => {
    if (timer !== undefined) clearTimeout(timer);
    seq += 1;
    mentionResults.set({ query: "", files: [], symbols: [] });
  };

  return { mentionResults, searchMentions, clearMentions };
}

export type MentionsState = ReturnType<typeof createMentions>;
