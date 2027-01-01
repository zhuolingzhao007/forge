import { describe, expect, test } from "nsh/test";
import { agentDomId } from "../../src/lib/agentLanes";
import { createRoleAdmin } from "../../src/state/roleAdmin";
import type { RoleSaveInput } from "../../src/types/agentTeam";

describe("agentDomId", () => {
  test("M1-28 maps builtin role id to literal underscore DOM segment", () => {
    expect(agentDomId("builtin:researcher")).toBe("builtin_researcher");
  });

  test("M1-28 converts slashes, colons, spaces and non-ASCII letters to safe DOM ids", () => {
    for (const raw of ["a/b:c", "team member 1", "角色/研究员:一", "builtin:engineering-manager"]) {
      const result = agentDomId(raw);
      expect(result.length > 0).toBe(true);
      expect(/^[A-Za-z0-9_-]+$/.test(result)).toBe(true);
    }
    expect(agentDomId("a/b:c")).not.toContain(":");
    expect(agentDomId("a/b:c")).not.toContain("/");
  });

  test("M1-28 leaves plain id with hyphen and underscore unchanged", () => {
    expect(agentDomId("custom-role_1")).toBe("custom-role_1");
  });
});

describe("roleAdmin.saveRole re-entry protection (M1-25)", () => {
  const input: RoleSaveInput = { name: "Custom Role", instructions: "Do the work." };

  test("M1-25 concurrent saveRole calls coalesce into a single save request while completion still refreshes and allows next save", async () => {
    let calls = 0;
    let agentsLoads = 0;
    const admin = createRoleAdmin({} as never, {
      loadAgents: async () => {
        agentsLoads += 1;
      },
      saveAgent: async (body) => {
        calls += 1;
        await new Promise((resolve) => setTimeout(resolve, 30));
        return {
          id: "custom-1", alias: "custom-1", name: body.name, description: "", role: null, avatar: null,
          instructions: body.instructions, model: null, thinkingLevel: null, skills: [], tools: [],
          roleWrite: null, outputKind: null, canDelegate: false, builtin: false, revision: calls, archived: false,
        };
      },
    });

    const [r1, r2] = await Promise.all([admin.saveRole(input), admin.saveRole(input)]);
    expect(calls).toBe(1);
    expect(r1.id).toBe("custom-1");
    expect(r2.id).toBe("custom-1");
    expect(agentsLoads).toBe(1);

    // Positive control: lock releases after completion so a later distinct save runs again.
    await admin.saveRole(input);
    expect(calls).toBe(2);
  });

  test("M1-25 failed save releases lock so retry can succeed", async () => {
    let calls = 0;
    const admin = createRoleAdmin({} as never, {
      loadAgents: async () => {},
      saveAgent: async (body) => {
        calls += 1;
        if (calls === 1) throw new Error("revision conflict");
        return {
          id: "custom-retry", alias: "custom-retry", name: body.name, description: "", role: null, avatar: null,
          instructions: body.instructions, model: null, thinkingLevel: null, skills: [], tools: [],
          roleWrite: null, outputKind: null, canDelegate: false, builtin: false, revision: 2, archived: false,
        };
      },
    });
    await expect(admin.saveRole(input)).rejects.toThrow("revision conflict");
    const saved = await admin.saveRole(input);
    expect(saved.id).toBe("custom-retry");
    expect(calls).toBe(2);
  });
});
