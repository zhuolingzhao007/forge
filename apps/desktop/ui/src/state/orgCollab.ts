import { signal } from "nsh";
import { api } from "../api";
import type { DirectedNoteView } from "../types/orgTeam";
import type { StoreCore } from "./core";

type LimitInboxItem = { id: string; kind: string; status: string; payload: unknown };

/** Directed slot-to-slot collaboration notes and send actions for an active org mission. */
export function createOrgCollab(_core: StoreCore) {
  const collabNotes = signal<DirectedNoteView[]>([]);
  const collabLimitInbox = signal<LimitInboxItem[]>([]);
  const collabTargetSlot = signal<string | null>(null);
  const collabBusy = signal(false);

  let loadSeq = 0;

  const setCollabTarget = (slotId: string | null): void => {
    collabTargetSlot.set(slotId);
  };

  const loadCollabNotes = async (missionId: string): Promise<void> => {
    if (!missionId) return;
    const seq = ++loadSeq;
    try {
      const res = await api("/mission/directed-notes", { id: missionId });
      if (seq !== loadSeq) return;
      collabNotes.set(res.notes || []);
      collabLimitInbox.set(res.limitInbox || []);
    } catch {
      // Ignore transient load failures; keep last known notes.
    }
  };

  const sendCollabMessage = async (missionId: string, text: string): Promise<void> => {
    const trimmed = text.trim();
    if (!missionId || !trimmed || collabBusy()) return;
    collabBusy.set(true);
    try {
      const target = collabTargetSlot();
      await api("/mission/message", {
        id: missionId,
        text: trimmed,
        ...(target ? { toSlot: target } : {}),
      });
      await loadCollabNotes(missionId);
    } catch {
      // Send failure leaves draft input to caller; no modal error needed here.
    } finally {
      collabBusy.set(false);
    }
  };

  return {
    collabNotes,
    collabLimitInbox,
    collabTargetSlot,
    collabBusy,
    setCollabTarget,
    loadCollabNotes,
    sendCollabMessage,
  };
}
