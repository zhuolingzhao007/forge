import { describe, expect, test } from "nsh/test";
import { createForgeMock, openForge, textIncludes, waitText } from "../support/forgeMock";
import type { VerificationItem } from "../../src/types";

const PROJECT = {
  id: "proj-v",
  name: "Forge",
  root: "/tmp/forge-verify-context",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

const RUN_ROW = {
  id: "run-v1",
  threadId: "thread-v1",
  projectId: "proj-v",
  project: "Forge",
  request: "修改登录逻辑",
  status: "completed",
  strategy: "focused",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_002_500,
};

function makeDetail(verification: VerificationItem[]) {
  return {
    run: { ...RUN_ROW, transcriptError: null, model: "magpie / flash" },
    events: [],
    report: null,
    toolCalls: [],
    files: [{ path: "src/auth.rs", tool: "edit_file" }],
    verification,
    plan: null,
    attachments: [],
    transcript: "已经修改了登录逻辑。",
    segments: [],
    threadId: "thread-v1",
    usage: null,
    contextUsage: null,
    model: "magpie / flash",
    skills: [],
  };
}

const L1_FAILED: VerificationItem = {
  outcome: "failed",
  level: "L1",
  result: {
    outcome: "failed",
    duration_ms: 320,
    checks: [{ check_id: "cargo check", kind: "type-check", outcome: "failed", duration_ms: 320 }],
    missing_checks: [],
  },
};

type ResultPayload = NonNullable<VerificationItem["result"]>;

const L2_RESULT: ResultPayload = {
    outcome: "passed",
    duration_ms: 1250,
    checks: [
      { check_id: "cargo check", kind: "type-check", outcome: "passed", duration_ms: 300 },
      { check_id: "cargo test", kind: "test", outcome: "passed", duration_ms: 950 },
    ],
    missing_checks: [],
};

const L2_ITEM: VerificationItem = { outcome: "passed", level: "L2", result: L2_RESULT };

const QUICK_L1_RESULT: ResultPayload = {
  outcome: "passed",
  duration_ms: 300,
  checks: [{ check_id: "cargo check", kind: "type-check", outcome: "passed", duration_ms: 300 }],
  missing_checks: [],
};

const L1_ITEM: VerificationItem = { outcome: "passed", level: "L1", result: QUICK_L1_RESULT };

describe("manual verification stays in the task context", () => {
  const TURN_KEY = "run-" + RUN_ROW.id;
  test("TV-1 re-check from a turn's card runs the chosen checks in the current project and keeps the chat open", async () => {
    let currentVerification: VerificationItem[] = [L1_FAILED];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], runs: [RUN_ROW], settings: { projectId: "proj-v" } },
      routes: {
        "/events": () => makeDetail(currentVerification),
        "/project/tree": { files: [], truncated: false },
        "/verify": (body: Record<string, unknown>) => {
          expect(body.run_id).toBe("run-v1");
          expect(body.projectId).toBe("proj-v");
          if (body.level === "L1") {
            currentVerification = [L1_ITEM];
            return { ok: true, level: "L1", result: QUICK_L1_RESULT };
          }
          currentVerification = [L2_ITEM];
          return { ok: true, level: "L2", result: L2_RESULT };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:task-open-thread-v1");
    await app.waitFor("id:turn-verify-rerun-" + TURN_KEY, { timeout: 2000 });
    await waitText(app, "cargo check");

    await app.press("id:turn-verify-rerun-" + TURN_KEY);
    await app.waitFor("id:turn-verify-option-L2", { timeout: 1500 });
    expect(textIncludes(app, "快速检查（类型与 lint）")).toBe(true);
    expect(textIncludes(app, "完整检查（含测试）")).toBe(true);
    await app.press("id:turn-verify-option-L2");

    await app.waitUntil(() => textIncludes(app, "cargo test") && textIncludes(app, "L2 验证通过"), { timeout: 2000 });
    expect(mock.count("/verify")).toBe(1);
    expect(mock.last("/verify")?.body.level).toBe("L2");
    // Stays in the current conversation without any Run id banner or dedicated verify page.
    expect(app.shows("id:composer-input")).toBe(true);
    expect(app.shows("id:nav-verify")).toBe(false);
    expect(textIncludes(app, "Run run-v1")).toBe(false);
  });

  test("TV-2 offers a manual run-check action on a modified turn that has no verification result yet", async () => {
    let currentVerification: VerificationItem[] = [];
    const mock = createForgeMock({
      bootstrap: { projects: [PROJECT], runs: [RUN_ROW], settings: { projectId: "proj-v" } },
      routes: {
        "/events": () => makeDetail(currentVerification),
        "/project/tree": { files: [], truncated: false },
        "/verify": () => {
          currentVerification = [L1_ITEM];
          return { ok: true, level: "L1", result: QUICK_L1_RESULT };
        },
      },
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:task-open-thread-v1");
    await app.waitFor("id:turn-verify-run-" + TURN_KEY, { timeout: 2000 });
    expect(app.shows("id:turn-verify-rerun-" + TURN_KEY)).toBe(false);

    await app.press("id:turn-verify-run-" + TURN_KEY);
    await app.waitFor("id:turn-verify-option-L1", { timeout: 1500 });
    await app.press("id:turn-verify-option-L1");

    await app.waitFor("id:turn-verify-rerun-" + TURN_KEY, { timeout: 2000 });
    expect(mock.last("/verify")?.body.level).toBe("L1");
    expect(textIncludes(app, "cargo check")).toBe(true);
    expect(app.shows("id:turn-verify-run-" + TURN_KEY)).toBe(false);
  });
});
