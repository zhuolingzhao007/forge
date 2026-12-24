import { describe, expect, test } from "nsh/test";
import {
  defaultScopeModeOf,
  findingScopeMode,
  isProjectBindableKind,
  pointerScopeLabel,
  proposalScopeBadge,
  proposalScopeProjectId,
} from "../../src/lib/evolutionScope";

describe("evolutionScope helpers", () => {
  test("project-bindable targets vs runtime-global targets", () => {
    for (const k of ["knowledge", "skill", "workflow", "context_policy", "agent"]) {
      expect(isProjectBindableKind(k)).toBe(true);
      expect(defaultScopeModeOf({ target_kind: k, proposed_change: {} })).toBe("project");
    }
    for (const k of ["tool", "provider", "runtime_component", "team", "playbook"]) {
      expect(isProjectBindableKind(k)).toBe(false);
      expect(defaultScopeModeOf({ target_kind: k, proposed_change: {} })).toBe("global");
    }
    expect(
      defaultScopeModeOf({
        target_kind: "workflow",
        proposed_change: { scope_preference: "global" },
      }),
    ).toBe("global");
  });

  test("proposalScopeProjectId reads explicit project_scope_id and knowledge scope", () => {
    expect(
      proposalScopeProjectId({ target_kind: "skill", proposed_change: { project_scope_id: "p9" } }),
    ).toBe("p9");
    expect(
      proposalScopeProjectId({ target_kind: "skill", proposed_change: { project_scope_id: "global" } }),
    ).toBe(null);
    expect(
      proposalScopeProjectId({ target_kind: "knowledge", proposed_change: { scope: { projectId: "p2" } } }),
    ).toBe("p2");
    expect(
      proposalScopeProjectId({ target_kind: "knowledge", proposed_change: { scope: { projectId: "global" } } }),
    ).toBe(null);
  });

  test("proposalScopeBadge labels current project, other project and global", () => {
    const projects = [
      { id: "p1", name: "Alpha" },
      { id: "p2", name: "Beta" },
    ];
    expect(
      proposalScopeBadge({ target_kind: "knowledge", proposed_change: { project_scope_id: "p1" } }, projects, "p1"),
    ).toBe("本项目");
    expect(
      proposalScopeBadge({ target_kind: "skill", proposed_change: { project_scope_id: "p2" } }, projects, "p1"),
    ).toBe("Beta");
    expect(
      proposalScopeBadge({ target_kind: "skill", proposed_change: { scope_preference: "global" } }, projects, "p1"),
    ).toBe("全局");
    expect(proposalScopeBadge({ target_kind: "tool", proposed_change: {} }, projects, "p1")).toBe("全局");
  });

  test("findingScopeMode defaults project except team/global and pointerScopeLabel is friendly", () => {
    expect(findingScopeMode({ targetKind: "skill" })).toBe("project");
    expect(findingScopeMode({ targetKind: "skill", scope: "global" })).toBe("global");
    expect(findingScopeMode({ targetKind: "team", scope: "project" })).toBe("global");
    expect(pointerScopeLabel("project", "p1", "p1", [{ id: "p1", name: "Alpha" }])).toBe("本项目");
    expect(pointerScopeLabel("project", "p2", "p1", [{ id: "p2", name: "Beta" }])).toBe("Beta");
    expect(pointerScopeLabel("global", "*", "p1")).toBe("全局");
  });
});
