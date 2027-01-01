import { signal } from "nsh";
import { api } from "../api";
import type { RoleInfo, RoleSaveInput } from "../types/agentTeam";
import type { StoreCore } from "./core";

const errorMessage = (err: unknown): string => (err instanceof Error ? err.message : String(err));

/** Dialog lifecycle, form draft and CRUD actions for agent role definitions. */
export function createRoleAdmin(
  _core: StoreCore,
  deps: {
    loadAgents: () => Promise<void>;
    saveAgent?: (input: RoleSaveInput) => Promise<RoleInfo>;
  },
) {
  const saveAgent = deps.saveAgent ?? ((input: RoleSaveInput) => api("/agents/save", input).then((r) => r.agent));
  let inflightSave: Promise<RoleInfo> | null = null;
  const roleEditorOpen = signal(false);
  const roleEditorAgentId = signal<string | null>(null);

  const roleDraftName = signal("");
  const roleDraftDescription = signal("");
  const roleDraftInstructions = signal("");
  const roleDraftRoleWrite = signal("inherit");
  const roleDraftOutputKind = signal("patch");
  const roleDraftThinkingLevel = signal("medium");
  const roleDraftCanDelegate = signal(false);
  const roleDraftBaseRevision = signal<number | undefined>(undefined);
  const roleEditorSaving = signal(false);
  const roleEditorError = signal("");

  let loadSeq = 0;

  const openRoleEditor = (agentId: string | null) => {
    const seq = ++loadSeq;
    roleEditorAgentId.set(agentId);
    roleEditorError.set("");
    roleEditorSaving.set(false);
    roleDraftName.set("");
    roleDraftDescription.set("");
    roleDraftInstructions.set("");
    roleDraftRoleWrite.set("inherit");
    roleDraftOutputKind.set("patch");
    roleDraftThinkingLevel.set("medium");
    roleDraftCanDelegate.set(false);
    roleDraftBaseRevision.set(undefined);
    roleEditorOpen.set(true);

    if (!agentId) return;
    void api("/agents/detail", { id: agentId })
      .then((res) => {
        if (seq !== loadSeq || !roleEditorOpen() || roleEditorAgentId() !== agentId) return;
        const detail = res.agent;
        roleDraftName.set(detail.name || "");
        roleDraftDescription.set(detail.description || "");
        roleDraftInstructions.set(detail.instructions || "");
        roleDraftRoleWrite.set(detail.roleWrite || "inherit");
        roleDraftOutputKind.set(detail.outputKind || "patch");
        roleDraftThinkingLevel.set(detail.thinkingLevel || "medium");
        roleDraftCanDelegate.set(!!detail.canDelegate);
        roleDraftBaseRevision.set(detail.revision);
      })
      .catch((err) => {
        if (seq === loadSeq) roleEditorError.set(errorMessage(err));
      });
  };

  const closeRoleEditor = () => {
    loadSeq += 1;
    roleEditorOpen.set(false);
  };

  const getRoleDetail = async (id: string): Promise<RoleInfo> => {
    const res = await api("/agents/detail", { id });
    return res.agent;
  };

  const saveRole = (input: RoleSaveInput): Promise<RoleInfo> => {
    if (inflightSave) return inflightSave;
    inflightSave = (async () => {
      try {
        const agent = await saveAgent(input);
        await deps.loadAgents();
        return agent;
      } finally {
        inflightSave = null;
      }
    })();
    return inflightSave;
  };

  const duplicateRole = async (id: string, name?: string): Promise<RoleInfo> => {
    const res = await api("/agents/duplicate", { id, ...(name ? { name } : {}) });
    await deps.loadAgents();
    return res.agent;
  };

  const archiveRole = async (id: string): Promise<void> => {
    await api("/agents/archive", { id });
    await deps.loadAgents();
    closeRoleEditor();
  };

  return {
    roleEditorOpen,
    roleEditorAgentId,
    roleDraftName,
    roleDraftDescription,
    roleDraftInstructions,
    roleDraftRoleWrite,
    roleDraftOutputKind,
    roleDraftThinkingLevel,
    roleDraftCanDelegate,
    roleDraftBaseRevision,
    roleEditorSaving,
    roleEditorError,
    openRoleEditor,
    closeRoleEditor,
    getRoleDetail,
    saveRole,
    duplicateRole,
    archiveRole,
  };
}
