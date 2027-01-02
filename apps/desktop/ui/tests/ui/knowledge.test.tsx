import type { ResponseBody } from "../../src/api";
import { describe, expect, test } from "nsh/test";
import { createStateFixture } from "../support/stateFixture";
import { createKnowledge } from "../../src/state/knowledge";
import { createForgeMock, proposal, type BootstrapOverrides, type MockRoutes, openForge, textIncludes, waitText } from "../support/forgeMock";

const PROJECT = {
  id: "proj-1",
  name: "Forge",
  root: "/tmp/forge-project",
  createdAt: 1_700_000_000_000,
  updatedAt: 1_700_000_000_000,
};

function memoryResponse(): ResponseBody<"/knowledge"> {
  return {
    items: [
      {
        id: "k1",
        projectId: "proj-1",
        kind: "fact",
        title: "接口字段使用 camelCase",
        content: "所有 API 响应字段使用 camelCase。",
        source: "ui",
        enabled: true,
        appliedCount: 3,
        lastAppliedAt: 1_700_000_004_000,
        citedCount: 1,
        createdAt: 1_700_000_000_000,
        updatedAt: 1_700_000_001_000,
      },
      {
        id: "k2",
        projectId: null,
        kind: "pitfall",
        title: "旧约定已停用",
        content: "不要再用 snake_case 作为响应字段。",
        source: "ui",
        enabled: false,
        appliedCount: 0,
        lastAppliedAt: null,
        citedCount: 0,
        createdAt: 1_700_000_000_000,
        updatedAt: 1_700_000_002_000,
      },
    ],
    experiences: [
      {
        id: "e1",
        title: "同一文件不重复整读",
        rule: "仍在上下文里的文件不要再次整读。",
        status: "active",
        occurrences: 8,
        confidence: 0.95,
        createdAt: 1_700_000_000_000,
        lastAppliedAt: 1_700_000_004_000,
        appliedCount: 5,
        citedCount: 2,
        policy: "pinned",
        injected: true,
        projectId: "proj-1",
        scope: "project",
      },
      {
        id: "e2",
        title: "旧经验",
        rule: "已经过时的经验。",
        status: "active",
        occurrences: 2,
        confidence: 0.3,
        createdAt: 1_700_000_000_000,
        lastAppliedAt: null,
        appliedCount: 1,
        citedCount: 0,
        policy: "muted",
        injected: false,
        projectId: null,
        scope: "global",
      },
    ],
    playbook: null,
    instructions: [
      {
        name: "CLAUDE.md",
        totalChars: 4891,
        injectedChars: 4891,
        truncated: false,
        mode: "full",
        indexedEntries: 0,
        recentEntries: 0,
        injectedContent: "Always run tests.",
      },
      {
        name: ".agent/memory.md",
        totalChars: 28960,
        injectedChars: 8000,
        truncated: true,
        mode: "index_recent",
        indexedEntries: 64,
        recentEntries: 8,
        injectedContent:
          "Project memory (.agent/memory.md): 64 entries.\n\n### Memory index\n1. [命令与环境] 测试命令\n\n### Recent memory entries (full, newest last)\n- [2026-12-22 ×1] TAIL-MARKER latest lesson",
      },
    ],
    lastManifest: {
      runId: "run-12345678",
      createdAt: 1_700_000_005_000,
      source: "chat",
      budget: 8000,
      usedTokens: 4756,
      items: [
        { kind: "instruction", id: "project-instructions:CLAUDE.md", tokens: 1655 },
        { kind: "knowledge", id: "project-knowledge", tokens: 180 },
      ],
      dropped: [{ kind: "skill", id: "review-changes", tokens: 900 }],
    },
  };
}

function memoryRoutes(overrides: MockRoutes = {}): MockRoutes {
  return {
    "/knowledge": memoryResponse(),
    "/knowledge_add": ({ project_id, ...fields }) => ({
      item: { ...memoryResponse().items[0], ...fields, projectId: project_id, id: "k-new", appliedCount: 0 },
    }),
    "/knowledge_update": ({ project_id, ...fields }) => ({
      item: { ...memoryResponse().items[0], ...fields, projectId: project_id },
    }),
    "/knowledge_delete": { ok: true },
    "/knowledge_toggle": (body) => ({ ok: true, enabled: body.enabled }),
    "/experience_status": (body) => ({ ok: true, status: body.status, policy: body.status === "active" ? "pinned" : "muted" }),
    "/knowledge/from_experience": {
      proposal: { ...proposal.knowledgePromoted, id: "prop-xyz12345", status: "candidate", target_kind: "knowledge" },
    },
    ...overrides,
  };
}

async function openMemory(bootstrap: BootstrapOverrides = { projects: [PROJECT], settings: { projectId: "proj-1" } }, routes: MockRoutes = {}) {
  const mock = createForgeMock({ bootstrap, routes: memoryRoutes(routes) });
  const app = await openForge(mock);
  await waitText(app, "今天想让 Forge 做什么？");
  await app.press("id:settings-open");
  await app.waitFor("id:settings-tab-memory");
  await app.press("id:settings-tab-memory");
  await waitText(app, "项目记忆");
  return { mock, app };
}

describe("Memory Center", () => {
  test("switching projects releases the previous knowledge draft, rules and manifest", async () => {
    const other = { id: "other", name: "Other", root: "/tmp/other" };
    const { app, mock } = await openMemory({ projects: [PROJECT, other] });
    await app.waitFor("id:knowledge-edit-k1");
    await app.press("id:knowledge-edit-k1");
    await waitText(app, "编辑知识 · k1");
    await app.press("id:settings-close");
    await app.press("id:composer-project-trigger");
    await app.waitFor("id:project-select-other");
    await app.press("id:project-select-other");
    mock.set("/knowledge", () => { throw new Error("memory offline"); });
    await app.press("id:sidebar-settings");
    await waitText(app, "memory offline");
    expect(mock.last("/knowledge")?.body.project_id).toBe(other.id);
    expect(app.value("id:knowledge-title")).toBe("");
    expect(app.shows("id:knowledge-edit-k1")).toBe(false);
    expect(textIncludes(app, "预算 4756")).toBe(false);
    expect(app.shows("id:instruction-toggle-CLAUDE.md")).toBe(false);
  });

  test("late memory reads and saves cannot overwrite a reopened project", async () => {
    const { core } = createStateFixture();
    core.project.set(PROJECT);
    let release!: () => void;
    const pending = new Promise<void>((resolve) => { release = resolve; });
    const mock = createForgeMock({ routes: {
      "/knowledge": async () => { await pending; return memoryResponse(); },
      "/knowledge_add": async () => { await pending; return { item: memoryResponse().items[0] }; },
    } });
    const state = createKnowledge(core, mock.api);
    const reading = state.loadKnowledge();
    const saving = state.addKnowledge("note", "old", "content");
    state.resetKnowledge();
    core.project.set({ id: "other", root: "/tmp/other", name: "Other" });
    expect(core.knowledgeBusy()).toBe(false);
    state.resetKnowledge();
    core.project.set(PROJECT);
    mock.set("/knowledge", { items: [], experiences: [], instructions: [], playbook: null, lastManifest: null });
    await state.loadKnowledge();
    release();
    await reading;
    expect(await saving).toBe(false);
    expect(mock.count("/knowledge")).toBe(2);
    expect(core.knowledgeItems()).toEqual([]);
    expect(state.knowledgeManifest()).toBeNull();
    expect(core.notice()).toBe("");
  });

  test("renders manifest, repo rules, project knowledge and auto experiences", async () => {
    const { app } = await openMemory();
    await waitText(app, "最近一次上下文注入");
    expect(textIncludes(app, "2 条项目知识 · 1 条启用经验 · 2 份仓库规则")).toBe(true);

    // Context manifest: what reached the model and what the budget dropped.
    expect(textIncludes(app, "预算 4756 / 8000 tokens")).toBe(true);
    expect(textIncludes(app, "来自对话 · 运行 run-1234")).toBe(true);
    expect(textIncludes(app, "project-knowledge")).toBe(true);
    expect(textIncludes(app, "180 tok")).toBe(true);
    expect(textIncludes(app, "因上下文预算被丢弃")).toBe(true);
    expect(textIncludes(app, "review-changes · 900 tok")).toBe(true);

    // Repo rules with size/truncation info and expandable injected content.
    await waitText(app, "仓库规则（自动读取，只读）");
    expect(app.texts()).toContain("CLAUDE.md");
    expect(textIncludes(app, "4891 / 4891 字")).toBe(true);
    expect(textIncludes(app, "8000 / 28960 字")).toBe(true);
    expect(textIncludes(app, "索引 + 最近 8 条")).toBe(true);
    expect(textIncludes(app, "64 条索引摘要 + 最近 8 条全文")).toBe(true);
    expect(textIncludes(app, "超长时按「索引摘要 + 最近条目全文」注入")).toBe(true);
    expect(textIncludes(app, "Always run tests.")).toBe(false);
    expect(textIncludes(app, "TAIL-MARKER")).toBe(false);
    await app.press("id:instruction-toggle-CLAUDE.md");
    await waitText(app, "Always run tests.");
    await app.press("id:instruction-toggle-.agent/memory.md");
    await waitText(app, "TAIL-MARKER");
    expect(textIncludes(app, "### Memory index")).toBe(true);
    expect(textIncludes(app, "read_file")).toBe(true);

    // Project knowledge cards show scope, enabled state and usage counters.
    await waitText(app, "接口字段使用 camelCase");
    expect(textIncludes(app, "已注入 3 次")).toBe(true);
    expect(textIncludes(app, "引用 1 次")).toBe(true);
    expect(textIncludes(app, "本项目")).toBe(true);
    expect(textIncludes(app, "全局")).toBe(true);
    expect(textIncludes(app, "已停用")).toBe(true);
    expect(app.shows("id:knowledge-edit-k1")).toBe(true);
    expect(app.shows("id:knowledge-delete-k1")).toBe(true);

    // Auto experiences are localized with policy, confidence and usage stats.
    await waitText(app, "同一文件不重复整读");
    expect(textIncludes(app, "置信 95%")).toBe(true);
    expect(textIncludes(app, "出现 8 次 · 已注入 5 次")).toBe(true);
    expect(textIncludes(app, "引用 2 次")).toBe(true);
    expect(textIncludes(app, "固定注入")).toBe(true);
    expect(textIncludes(app, "旧经验")).toBe(true);
    expect(textIncludes(app, "deprecated")).toBe(false);
    expect(app.shows("id:experience-toggle-e1")).toBe(true);
    expect(app.shows("id:experience-to-knowledge-e1")).toBe(true);
  });

  test("adds, edits, toggles and deletes project knowledge", async () => {
    const { mock, app } = await openMemory();
    await waitText(app, "接口字段使用 camelCase");

    // Add a project-scoped fact.
    await app.type("id:knowledge-title", "新约定");
    await app.type("id:knowledge-content", "所有提交都要跑测试。");
    await app.waitUntil(() => app.value("id:knowledge-title") === "新约定");
    await app.press("id:knowledge-add");
    await app.waitUntil(() => mock.count("/knowledge_add") >= 1);
    expect(mock.last("/knowledge_add")!.body).toEqual({
      project_id: "proj-1",
      kind: "fact",
      title: "新约定",
      content: "所有提交都要跑测试。",
    });
    await waitText(app, "已保存知识");
    await app.waitUntil(() => app.value("id:knowledge-title") === "");

    // Edit an existing item.
    await app.press("id:knowledge-edit-k1");
    await waitText(app, "编辑知识 · k1");
    expect(app.value("id:knowledge-title")).toBe("接口字段使用 camelCase");
    expect(app.value("id:knowledge-content")).toBe("所有 API 响应字段使用 camelCase。");
    await app.clear("id:knowledge-title");
    await app.type("id:knowledge-title", "API 字段 camelCase");
    await app.press("id:knowledge-add");
    await app.waitUntil(() => mock.count("/knowledge_update") >= 1);
    expect(mock.last("/knowledge_update")!.body).toEqual({
      id: "k1",
      project_id: "proj-1",
      kind: "fact",
      title: "API 字段 camelCase",
      content: "所有 API 响应字段使用 camelCase。",
    });
    await waitText(app, "已更新知识");

    // Toggle enable/disable in both directions.
    await app.press("id:knowledge-toggle-k1");
    await app.waitUntil(() => mock.count("/knowledge_toggle") >= 1);
    expect(mock.last("/knowledge_toggle")!.body).toEqual({ id: "k1", enabled: false });
    await waitText(app, "已停用知识");
    await app.press("id:knowledge-toggle-k2");
    await app.waitUntil(() => mock.count("/knowledge_toggle") >= 2);
    expect(mock.last("/knowledge_toggle")!.body).toEqual({ id: "k2", enabled: true });
    await waitText(app, "已启用知识");

    // Delete.
    await app.press("id:knowledge-delete-k1");
    await app.waitUntil(() => mock.count("/knowledge_delete") >= 1);
    expect(mock.last("/knowledge_delete")!.body).toEqual({ id: "k1" });
    await waitText(app, "已删除知识");
  });

  test("toggles experiences and turns an experience into a knowledge proposal", async () => {
    const { mock, app } = await openMemory();
    await waitText(app, "同一文件不重复整读");

    await app.press("id:experience-toggle-e1");
    await app.waitUntil(() => mock.count("/experience_status") >= 1);
    expect(mock.last("/experience_status")!.body).toEqual({ id: "e1", status: "deprecated" });
    await waitText(app, "已停用经验");

    await app.press("id:experience-toggle-e2");
    await app.waitUntil(() => mock.count("/experience_status") >= 2);
    expect(mock.last("/experience_status")!.body).toEqual({ id: "e2", status: "active" });
    await waitText(app, "已启用经验");

    await app.press("id:experience-to-knowledge-e1");
    await app.waitUntil(() => mock.count("/knowledge/from_experience") >= 1);
    expect(mock.last("/knowledge/from_experience")!.body).toEqual({
      experience_id: "e1",
      project_id: "proj-1",
    });
    await waitText(app, "已生成知识候选 prop-xyz");
    expect(textIncludes(app, "进化中心")).toBe(true);
  });

  test("without a project, knowledge defaults to global scope and rules show a hint", async () => {
    const mock = createForgeMock({
      routes: memoryRoutes({
        "/knowledge": {
          items: [],
          experiences: [],
          instructions: [],
          lastManifest: null,
          playbook: null,
        },
      }),
    });
    const app = await openForge(mock);
    await waitText(app, "今天想让 Forge 做什么？");
    await app.press("id:settings-open");
    await app.waitFor("id:settings-tab-memory");
    await app.press("id:settings-tab-memory");
    await waitText(app, "项目记忆");
    await waitText(app, "还没有知识条目");
    expect(textIncludes(app, "先在对话页选择项目")).toBe(true);
    expect(textIncludes(app, "还没有自动经验")).toBe(true);
    expect(textIncludes(app, "还没有记录。发送一次对话或运行团队任务后")).toBe(true);
    expect(textIncludes(app, "未选择项目，将保存为全局知识")).toBe(true);
    expect(textIncludes(app, "先在对话页选择项目，再整理该项目的记忆手册")).toBe(true);
    expect(app.enabled("id:memory-curate")).toBe(false);

    await app.type("id:knowledge-title", "全局约定");
    await app.type("id:knowledge-content", "适用于所有项目。");
    await app.waitUntil(() => app.value("id:knowledge-title") === "全局约定");
    await app.press("id:knowledge-add");
    await app.waitUntil(() => mock.count("/knowledge_add") >= 1);
    expect(mock.last("/knowledge_add")!.body).toEqual({
      project_id: null,
      kind: "fact",
      title: "全局约定",
      content: "适用于所有项目。",
    });
  });

  test("shows the active playbook and curates memory into an evolution proposal", async () => {
    const playbookResponse = {
      ...memoryResponse(),
      playbook: {
        revision: 2,
        content: "## 读取与上下文\n- 同一文件不要重复整读。",
        sourceIds: ["e1"],
        updatedAt: 1_700_000_006_000,
      },
    };
    const { mock, app } = await openMemory(undefined, {
      "/knowledge": playbookResponse,
      "/memory/curate": {
        proposal: { ...proposal.knowledgePromoted, id: "prop-pb-12345678", status: "candidate", target_kind: "playbook" },
        used_model: true,
        model_error: null,
      },
    });
    await waitText(app, "记忆手册 (Playbook)");
    await waitText(app, "rev 2");
    expect(textIncludes(app, "## 读取与上下文")).toBe(true);
    expect(textIncludes(app, "同一文件不要重复整读")).toBe(true);
    expect(textIncludes(app, "编译自 1 条经验")).toBe(true);

    await app.press("id:memory-curate");
    await app.waitUntil(() => mock.count("/memory/curate") >= 1);
    expect(mock.last("/memory/curate")!.body).toEqual({ project_id: "proj-1", use_model: true });
    await waitText(app, "已生成记忆手册候选 prop-pb-");
    expect(textIncludes(app, "（模型整理）")).toBe(true);
    expect(textIncludes(app, "进化中心")).toBe(true);

    // Model failure falls back to the deterministic compiler.
    mock.set("/memory/curate", {
      proposal: { ...proposal.knowledgePromoted, id: "prop-pb-22345678", status: "candidate", target_kind: "playbook" },
      used_model: false,
      model_error: "timeout",
    });
    await app.press("id:memory-curate");
    await app.waitUntil(() => mock.count("/memory/curate") >= 2);
    await waitText(app, "模型回退：规则整理");
  });
});
