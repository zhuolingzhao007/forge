export type OrgLandingInfo = {
  mode: "workspaceFiles" | "commitBranch";
  approval: "auto" | "human";
  targetBranch: string | null;
  allowPush: boolean;
};

export type DirectedNoteView = { fromSlot: string | null; toSlot: string; text: string; ts: number };

export type OrgEdgeKindValue = "report" | "chat" | "reviewPr" | "land";

export type SlotModelInput = { provider: string; id: string };

export type SlotOverridesInput = {
  model?: SlotModelInput | null;
  thinkingLevel?: string | null;
  tools?: string[] | null;
};

export type OrgSlotInfo = {
  slotId: string;
  agentId: string;
  parentSlot: string | null;
  responsibility: string | null;
  required: boolean;
  maxSwarm: number | null;
  overrides: SlotOverridesInput | null;
  agentName: string;
};

export type OrgEdgeInfo = { fromSlot: string; toSlot: string; kind: OrgEdgeKindValue };

export type OrgTeamInfo = {
  id: string;
  name: string;
  description: string;
  revision: number;
  builtin: boolean;
  archived: boolean;
  approverTitle: string | null;
  coordination: string;
  maxActiveAgents: number;
  allowTemporaryAgents: boolean;
  slots: OrgSlotInfo[];
  edges: OrgEdgeInfo[];
  landing?: OrgLandingInfo | null;
  claimGate?: boolean;
};

export type OrgTeamSummary = {
  id: string;
  name: string;
  description: string;
  activeRevision: number;
  builtin: boolean;
  memberCount: number;
  updatedAt: number;
};

export type OrgTeamSaveInput = {
  id?: string | null;
  name: string;
  description?: string;
  approverTitle?: string | null;
  coordination?: string;
  maxActiveAgents?: number;
  allowTemporaryAgents?: boolean;
  slots: {
    slotId: string;
    agentId: string;
    parentSlot?: string | null;
    responsibility?: string | null;
    required?: boolean;
    maxSwarm?: number | null;
    overrides?: SlotOverridesInput | null;
  }[];
  edges?: OrgEdgeInfo[];
  baseRevision?: number | null;
  landing?: Partial<OrgLandingInfo> | null;
  claimGate?: boolean;
};
