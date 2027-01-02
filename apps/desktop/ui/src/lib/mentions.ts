import type { MentionSymbol } from "../types";

export function fileMention(path: string): string {
  return path.split("/").map(encodeURIComponent).join("/");
}

export function symbolMention(symbol: MentionSymbol): string {
  return fileMention(symbol.path) + ":" + symbol.line + "#" + symbol.name;
}
