import { signal } from "nsh";
import { createStateCommands, toPublicState } from "../publicState";

export function createVerificationState() {
  const verifyBusy = signal(false);
  const verifyTurnId = signal<string | null>(null);
  const state = { verifyBusy, verifyTurnId };
  return { view: toPublicState(state), commands: createStateCommands(state) };
}

export type VerificationState = ReturnType<typeof createVerificationState>;
