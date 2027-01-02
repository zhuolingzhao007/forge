import { signal } from "nsh";
import type { ExperienceItem, KnowledgeItem } from "../../types";
import { createStateCommands, toPublicState } from "../publicState";

export function createKnowledgeState() {
  const knowledgeItems = signal<KnowledgeItem[]>([]);
  const experiences = signal<ExperienceItem[]>([]);
  const knowledgeBusy = signal(false);
  const state = { knowledgeItems, experiences, knowledgeBusy };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type KnowledgeState = ReturnType<typeof createKnowledgeState>;
