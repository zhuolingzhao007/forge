import { signal } from "nsh";
import { api } from "../api";
import { t } from "../i18n";
import { moveOrgSlotParent, removeOrgSlot, validateOrgDraft, type OrgTeamDraft } from "../lib/orgDraft";
import { defaultOrgLanding, landingForSave, normalizeLanding } from "../lib/orgLanding";
import type { OrgLandingInfo, OrgTeamInfo, OrgTeamSaveInput, OrgTeamSummary } from "../types/orgTeam";
import type { StoreCore } from "./core";

const errorMessage = (err: unknown): string => (err instanceof Error ? err.message : String(err));

function draftFromInfo(team: OrgTeamInfo): OrgTeamDraft {
  return {
    id: team.id,
    name: team.name,
    description: team.description ?? "",
    approverTitle: team.approverTitle ?? "",
    maxActiveAgents: team.maxActiveAgents,
    allowTemporaryAgents: team.allowTemporaryAgents,
    coordination: team.coordination,
    builtin: team.builtin,
    slots: team.slots.map((s) => ({
      slotId: s.slotId,
      agentId: s.agentId,
      parentSlot: s.parentSlot,
      responsibility: s.responsibility ?? "",
      required: s.required,
      maxSwarm: s.maxSwarm,
      overrides: s.overrides,
    })),
    edges: team.edges.map((e) => ({ fromSlot: e.fromSlot, toSlot: e.toSlot, kind: e.kind })),
    baseRevision: team.revision,
    landing: normalizeLanding(team.landing),
    claimGate: team.claimGate ?? false,
  };
}

function parsePositiveOrDraft(text: string, fallback: number): number {
  if (text.trim() === "") return 0;
  const n = Number(text);
  return Number.isNaN(n) ? fallback : n;
}

/** Organization template list, selected draft, validation and persistence actions. */
export function createOrgTeams(core: Pick<StoreCore, "project" | "missionConfirmMode">) {
  const orgTeams = signal<OrgTeamSummary[]>([]);
  const selectedOrgTeamId = signal<string | null>(null);
  const orgTeamDetail = signal<OrgTeamInfo | null>(null);
  const orgDraft = signal<OrgTeamDraft | null>(null);
  const selectedOrgSlotId = signal<string | null>(null);
  const orgMaxSwarmText = signal("");
  const orgMaxAgentsText = signal("");
  const orgTeamError = signal("");
  const orgTeamSaving = signal(false);
  const activeOrgMissionId = signal<string | null>(null);
  const orgAgentPickerOpen = signal(false);

  let selectSeq = 0;
  let listSeq = 0;

  const selectedSlot = () => {
    const id = selectedOrgSlotId();
    return orgDraft()?.slots.find((s) => s.slotId === id) ?? null;
  };

  const syncSlotText = (draft: OrgTeamDraft, slotId: string | null) => {
    const slot = draft.slots.find((s) => s.slotId === slotId);
    orgMaxSwarmText.set(slot?.maxSwarm == null ? "" : String(slot.maxSwarm));
  };

  const applyDraft = (next: OrgTeamDraft) => {
    orgDraft.set(next);
    const current = selectedOrgSlotId();
    const nextSelected = current && next.slots.some((s) => s.slotId === current)
      ? current
      : next.slots[0]?.slotId ?? null;
    selectedOrgSlotId.set(nextSelected);
    syncSlotText(next, nextSelected);
    orgMaxAgentsText.set(String(next.maxActiveAgents));
  };

  const patchSelectedSlot = (patch: Partial<OrgTeamDraft["slots"][number]>) => {
    const draft = orgDraft();
    const slotId = selectedOrgSlotId();
    if (!draft || !slotId) return;
    orgDraft.set({
      ...draft,
      slots: draft.slots.map((s) => (s.slotId === slotId ? { ...s, ...patch } : s)),
    });
  };

  const refreshTeamSummaries = async (): Promise<OrgTeamSummary[]> => {
    const res = await api("/teams/list", {});
    const list = res.teams || [];
    orgTeams.set(list);
    return list;
  };

  const selectOrgTeam = async (id: string): Promise<void> => {
    selectedOrgTeamId.set(id);
    const seq = ++selectSeq;
    try {
      const res = await api("/teams/detail", { id });
      if (seq !== selectSeq) return;
      const draft = draftFromInfo(res.team);
      orgTeamDetail.set(res.team);
      orgDraft.set(draft);
      const firstSlot = draft.slots[0]?.slotId ?? null;
      selectedOrgSlotId.set(firstSlot);
      syncSlotText(draft, firstSlot);
      orgMaxAgentsText.set(String(draft.maxActiveAgents));
      orgTeamError.set("");
      activeOrgMissionId.set(null);
      orgAgentPickerOpen.set(false);
    } catch (err) {
      if (seq === selectSeq) orgTeamError.set(errorMessage(err));
    }
  };

  const loadOrgTeams = async (): Promise<void> => {
    const seq = ++listSeq;
    try {
      const res = await api("/teams/list", {});
      if (seq !== listSeq) return;
      const list = res.teams || [];
      orgTeams.set(list);
      if (!orgDraft()) {
        if (list.length === 0) {
          orgTeamDetail.set(null);
          selectedOrgTeamId.set(null);
          return;
        }
        const current = selectedOrgTeamId();
        const target = (current && list.some((t) => t.id === current) ? current : list[0]!.id);
        await selectOrgTeam(target);
      }
    } catch (err) {
      if (seq === listSeq) orgTeamError.set(`${t("orgTeam.loadFailed")}: ${errorMessage(err)}`);
    }
  };

  const newOrgTeamDraft = () => {
    const starterAgent = orgDraft()?.slots[0]?.agentId ?? "builtin:executor";
    const draft: OrgTeamDraft = {
      id: null,
      name: t("orgTeam.newTeamName"),
      description: "",
      approverTitle: t("orgTeam.defaultApprover"),
      maxActiveAgents: 4,
      allowTemporaryAgents: true,
      coordination: "hierarchy",
      builtin: false,
      slots: [{
        slotId: "slot-1",
        agentId: starterAgent,
        parentSlot: null,
        responsibility: "",
        required: true,
        maxSwarm: 1,
        overrides: null,
      }],
      edges: [],
      landing: defaultOrgLanding(),
      claimGate: false,
    };
    ++selectSeq;
    orgTeamDetail.set(null);
    selectedOrgTeamId.set(null);
    orgDraft.set(draft);
    selectedOrgSlotId.set("slot-1");
    syncSlotText(draft, "slot-1");
    orgMaxAgentsText.set(String(draft.maxActiveAgents));
    orgTeamError.set("");
  };

  const saveOrgTeamDraft = async (): Promise<void> => {
    if (orgTeamSaving()) return;
    const draft = orgDraft();
    if (!draft) return;

    const maxAgents = parsePositiveOrDraft(orgMaxAgentsText(), draft.maxActiveAgents);
    const candidate = { ...draft, maxActiveAgents: maxAgents };
    const validation = validateOrgDraft(candidate);
    if (!validation.ok) {
      orgTeamError.set(t("orgTeam.invalidDraft", { reason: validation.reason }));
      return;
    }

    const body: OrgTeamSaveInput = {
      id: draft.id,
      name: draft.name.trim(),
      description: draft.description,
      approverTitle: draft.approverTitle,
      ...(draft.coordination ? { coordination: draft.coordination } : {}),
      maxActiveAgents: maxAgents,
      allowTemporaryAgents: draft.allowTemporaryAgents,
      slots: draft.slots.map((s) => ({
        slotId: s.slotId,
        agentId: s.agentId,
        parentSlot: s.parentSlot,
        responsibility: s.responsibility,
        required: s.required,
        maxSwarm: s.maxSwarm,
        ...(s.overrides ? { overrides: s.overrides } : {}),
      })),
      edges: draft.edges.map((e) => ({ fromSlot: e.fromSlot, toSlot: e.toSlot, kind: e.kind })),
      ...(draft.id && draft.baseRevision !== undefined ? { baseRevision: draft.baseRevision } : {}),
      landing: landingForSave(draft.landing),
      claimGate: draft.claimGate ?? false,
    };

    orgTeamSaving.set(true);
    orgTeamError.set("");
    try {
      const res = await api("/teams/save", body);
      const next = draftFromInfo(res.team);
      orgTeamDetail.set(res.team);
      selectedOrgTeamId.set(res.team.id);
      orgDraft.set(next);
      syncSlotText(next, selectedOrgSlotId());
      orgMaxAgentsText.set(String(next.maxActiveAgents));
      orgTeamError.set("");
      await refreshTeamSummaries();
    } catch (err) {
      orgTeamError.set(t("orgTeam.saveFailed", { message: errorMessage(err) }));
    } finally {
      orgTeamSaving.set(false);
    }
  };

  const duplicateSelectedOrgTeam = async (): Promise<void> => {
    if (orgTeamSaving()) return;
    const id = selectedOrgTeamId() || orgDraft()?.id;
    if (!id) return;
    orgTeamSaving.set(true);
    orgTeamError.set("");
    try {
      const res = await api("/teams/duplicate", { id });
      await refreshTeamSummaries();
      await selectOrgTeam(res.team.id);
    } catch (err) {
      orgTeamError.set(t("orgTeam.duplicateFailed", { message: errorMessage(err) }));
    } finally {
      orgTeamSaving.set(false);
    }
  };

  const archiveSelectedOrgTeam = async (): Promise<void> => {
    if (orgTeamSaving()) return;
    const id = selectedOrgTeamId() || orgDraft()?.id;
    if (!id || id.startsWith("builtin:")) return;
    orgTeamSaving.set(true);
    orgTeamError.set("");
    try {
      await api("/teams/archive", { id });
      const list = await refreshTeamSummaries();
      ++selectSeq;
      if (list[0]) {
        await selectOrgTeam(list[0].id);
      } else {
        orgDraft.set(null);
        orgTeamDetail.set(null);
        selectedOrgTeamId.set(null);
        selectedOrgSlotId.set(null);
        orgMaxSwarmText.set("");
      }
    } catch (err) {
      orgTeamError.set(t("orgTeam.archiveFailed", { message: errorMessage(err) }));
    } finally {
      orgTeamSaving.set(false);
    }
  };

  const runSelectedOrgTeam = async (objective: string): Promise<void> => {
    const text = objective.trim();
    if (!text) {
      orgTeamError.set(t("orgTeam.runObjectiveRequired"));
      return;
    }
    const teamId = selectedOrgTeamId() || orgDraft()?.id;
    if (!teamId) {
      orgTeamError.set(t("orgTeam.runObjectiveRequired"));
      return;
    }
    const project = core.project();
    if (!project) {
      orgTeamError.set(t("orgTeam.selectProjectFirst"));
      return;
    }
    orgTeamError.set("");
    try {
      const res = await api("/mission/create", {
        projectId: project.id,
        title: text.slice(0, 60),
        objective: text,
        pipeline: "team",
        policy: { teamTemplateId: teamId, confirmMode: core.missionConfirmMode() },
      });
      activeOrgMissionId.set(res.mission.id);
    } catch (err) {
      orgTeamError.set(t("orgTeam.runFailed", { message: errorMessage(err) }));
    }
  };

  const selectOrgSlot = (slotId: string) => {
    const draft = orgDraft();
    if (!draft || !draft.slots.some((s) => s.slotId === slotId)) return;
    selectedOrgSlotId.set(slotId);
    syncSlotText(draft, slotId);
  };

  const moveSelectedSlotParent = (parentSlot: string | null) => {
    const draft = orgDraft();
    const slotId = selectedOrgSlotId();
    if (!draft || !slotId) return;
    orgDraft.set(moveOrgSlotParent(draft, slotId, parentSlot));
  };

  const addOrgChildSlot = () => {
    const draft = orgDraft();
    if (!draft) return;
    const used = new Set(draft.slots.map((s) => s.slotId));
    let n = 1;
    while (used.has(`slot-${n}`)) n += 1;
    const slotId = `slot-${n}`;
    const parentSlot = selectedOrgSlotId() && draft.slots.some((s) => s.slotId === selectedOrgSlotId())
      ? selectedOrgSlotId()
      : null;
    const agentId = selectedSlot()?.agentId ?? draft.slots[0]?.agentId ?? "builtin:executor";
    const next: OrgTeamDraft = {
      ...draft,
      slots: [...draft.slots, { slotId, agentId, parentSlot, responsibility: "", required: true, maxSwarm: 1, overrides: null }],
    };
    orgDraft.set(next);
    selectedOrgSlotId.set(slotId);
    orgMaxSwarmText.set("1");
  };

  const deleteSelectedOrgSlot = () => {
    const draft = orgDraft();
    const slotId = selectedOrgSlotId();
    if (!draft || !slotId) return;
    const removedParent = draft.slots.find((s) => s.slotId === slotId)?.parentSlot ?? null;
    const next = removeOrgSlot(draft, slotId);
    orgDraft.set(next);
    const stillExists = removedParent !== null && next.slots.some((s) => s.slotId === removedParent);
    const nextSelected = stillExists ? removedParent : next.slots[0]?.slotId ?? null;
    selectedOrgSlotId.set(nextSelected);
    syncSlotText(next, nextSelected);
  };

  return {
    orgTeams,
    selectedOrgTeamId,
    orgTeamDetail,
    orgDraft,
    selectedOrgSlotId,
    orgMaxSwarmText,
    orgMaxAgentsText,
    orgTeamError,
    orgTeamSaving,
    activeOrgMissionId,
    orgAgentPickerOpen,
    selectedSlot,
    loadOrgTeams,
    selectOrgTeam,
    newOrgTeamDraft,
    saveOrgTeamDraft,
    duplicateSelectedOrgTeam,
    archiveSelectedOrgTeam,
    runSelectedOrgTeam,
    selectOrgSlot,
    moveSelectedSlotParent,
    addOrgChildSlot,
    deleteSelectedOrgSlot,
    setOrgDraftName: (name: string) => {
      const draft = orgDraft();
      if (draft) orgDraft.set({ ...draft, name });
    },
    setOrgDraftDescription: (description: string) => {
      const draft = orgDraft();
      if (draft) orgDraft.set({ ...draft, description });
    },
    setOrgDraftApprover: (approverTitle: string) => {
      const draft = orgDraft();
      if (draft) orgDraft.set({ ...draft, approverTitle });
    },
    setOrgLandingPatch: (patch: Partial<OrgLandingInfo>) => {
      const cur = orgDraft();
      if (!cur) return;
      orgDraft.set({ ...cur, landing: { ...normalizeLanding(cur.landing), ...patch } });
    },
    setOrgClaimGate: (value: boolean) => {
      const cur = orgDraft();
      if (cur) orgDraft.set({ ...cur, claimGate: value });
    },
    setOrgSlotResponsibility: (responsibility: string) => patchSelectedSlot({ responsibility }),
    onOrgMaxSwarmInput: (text: string) => {
      orgMaxSwarmText.set(text);
      patchSelectedSlot({ maxSwarm: text.trim() === "" ? null : Number(text) });
    },
    onOrgMaxAgentsInput: (text: string) => {
      orgMaxAgentsText.set(text);
      const draft = orgDraft();
      if (draft) orgDraft.set({ ...draft, maxActiveAgents: parsePositiveOrDraft(text, draft.maxActiveAgents) });
    },
    setSelectedSlotAgent: (agentId: string) => {
      patchSelectedSlot({ agentId });
      orgAgentPickerOpen.set(false);
    },
    setOrgAgentPickerOpen: (open: boolean) => orgAgentPickerOpen.set(open),
  };
}
