import { signal } from "nsh";
import { api } from "../api";
import type { MentionResults, MentionSymbol, Project } from "../types";

export function fileMention(path: string): string {
  return path.split("/").map(encodeURIComponent).join("/");
}

export function symbolMention(symbol: MentionSymbol): string {
  return fileMention(symbol.path) + ":" + symbol.line + "#" + symbol.name;
}

/** Debounced @file / @symbol autocomplete results for the composer. */
export function createMentions() {
  const mentionResults = signal<MentionResults>({ query: "", files: [], symbols: [] });
  let timer: number | undefined;
  let seq = 0;

  const searchMentions = (project: Project, query: string): void => {
    if (timer !== undefined) clearTimeout(timer);
    const my = ++seq;
    mentionResults.set({ query, files: [], symbols: [] });
    timer = setTimeout(async () => {
      try {
        const res = await api("/mentions", { projectId: project.id, workspace: project.root, query });
        if (my !== seq) return;
        mentionResults.set({
          query,
          files: res.files || [],
          symbols: res.symbols || [],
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
