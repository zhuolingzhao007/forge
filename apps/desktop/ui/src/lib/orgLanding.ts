import type { OrgLandingInfo } from "../types/orgTeam";

export function defaultOrgLanding(): OrgLandingInfo {
  return { mode: "workspaceFiles", approval: "auto", targetBranch: null, allowPush: false };
}

export function normalizeLanding(input?: Partial<OrgLandingInfo> | null): OrgLandingInfo {
  const defaults = defaultOrgLanding();
  if (!input) return defaults;
  return {
    mode: input.mode ?? defaults.mode,
    approval: input.approval ?? defaults.approval,
    targetBranch: input.targetBranch === undefined ? defaults.targetBranch : input.targetBranch,
    allowPush: input.allowPush ?? defaults.allowPush,
  };
}

export function landingForSave(input?: Partial<OrgLandingInfo> | null): OrgLandingInfo {
  const normalized = normalizeLanding(input);
  const branch = (normalized.targetBranch ?? "").trim();
  return {
    mode: normalized.mode || "workspaceFiles",
    approval: normalized.approval || "auto",
    targetBranch: branch === "" ? null : branch,
    allowPush: !!input?.allowPush,
  };
}
