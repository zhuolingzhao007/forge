import { signal } from "nsh";
import type { ReviewItem } from "../../lib/approvalReview";
import { toPublicState } from "../publicState";

/** Shared approval-detail presentation state used by chat and missions. */
export function createApprovalState() {
  const approvalDetailOpen = signal(false);
  const approvalSideDismissed = signal(false);
  const approvalDetailItem = signal<ReviewItem | null>(null);
  const state = { approvalDetailOpen, approvalSideDismissed, approvalDetailItem };
  const commands = {
    show(item: ReviewItem, missionSide = false) {
      approvalDetailItem.set(item);
      approvalDetailOpen.set(true);
      if (missionSide) approvalSideDismissed.set(false);
    },
    open() {
      approvalSideDismissed.set(false);
      approvalDetailOpen.set(true);
    },
    clear() {
      approvalDetailOpen.set(false);
      approvalDetailItem.set(null);
    },
    dismiss() {
      approvalSideDismissed.set(true);
      approvalDetailOpen.set(false);
    },
    resetDismissed() {
      approvalSideDismissed.set(false);
    },
  };
  return { view: toPublicState(state), commands };
}

export type ApprovalState = ReturnType<typeof createApprovalState>;
export type ApprovalCommands = ApprovalState["commands"];
