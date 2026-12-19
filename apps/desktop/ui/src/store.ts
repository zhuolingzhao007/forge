import { signal } from "nsh";
import { api } from "./api";
import type { EventItem, FileItem, Model, Project, Report, RunMeta, RunRow } from "./types";

export function createAppState() {
  const projects = signal<Project[]>([]);
  const runs = signal<RunRow[]>([]);
  const models = signal<Model[]>([]);
  const project = signal<Project | null>(null);
  const model = signal("auto");
  const draft = signal("");
  const busy = signal(false);
  const currentRun = signal<string | null>(null);
  const selectedRun = signal<string | null>(null);
  const currentPrompt = signal("");
  const transcript = signal("");
  const liveStatus = signal("选择项目，输入任务，发送即可开始");
  const events = signal<EventItem[]>([]);
  const files = signal<FileItem[]>([]);
  const report = signal<Report | null>(null);
  const runMeta = signal<RunMeta | null>(null);
  const settingsOpen = signal(false);
  const dataDir = signal("");
  const nav = signal("chat");

  const refreshBootstrap = async () => {
    try {
      const data = await api("/bootstrap");
      projects.set(data.projects || []);
      runs.set(data.runs || []);
      models.set(data.models || []);
      dataDir.set(data.dataDir || "");
      if (!project() && (data.projects || []).length > 0) {
        project.set(data.projects[0]);
      }
      const live = data.live || {};
      const rid = currentRun();
      if (rid && live[rid]) {
        transcript.set(live[rid].transcript || "");
        liveStatus.set(live[rid].status || "");
        if (busy() && !live[rid].running) {
          busy.set(false);
          await loadRun(rid);
        }
      }
    } catch (err) {
      liveStatus.set("连接后端失败: " + String(err));
    }
  };

  const loadRun = async (runId: string) => {
    selectedRun.set(runId);
    nav.set("chat");
    try {
      const data = await api("/events", { run_id: runId });
      events.set(data.events || []);
      files.set(data.files || []);
      report.set(data.report || null);
      runMeta.set(data.run || null);
      currentRun.set(runId);
      const live = (await api("/live")).runs || {};
      const run = runs().find((r) => r.id === runId);
      currentPrompt.set(run ? run.request : "");
      if (live[runId]) {
        transcript.set(live[runId].transcript || "");
        liveStatus.set(live[runId].status || "");
      } else {
        const rep = data.report;
        const lines: string[] = [];
        if (data.run) lines.push(`历史运行 · ${data.run.status} · ${data.run.strategy}`);
        if (rep) lines.push(`工具调用 ${rep.tool_calls} 次 · 修改文件 ${rep.files_changed} 个 · 耗时 ${rep.wall_time_ms}ms`);
        for (const f of data.files || []) {
          lines.push(`· ${f.tool === "write_file" ? "write_file" : "edit_file"} ${f.path}`);
        }
        if (rep && rep.verification_outcomes && rep.verification_outcomes.length > 0) {
          lines.push(`验证: ${rep.verification_outcomes.join(", ")}`);
        } else {
          lines.push("未执行验证");
        }
        transcript.set(lines.join("\n"));
        liveStatus.set(data.run ? `历史运行 · ${data.run.status}` : "");
      }
    } catch (err) {
      liveStatus.set("读取运行失败: " + String(err));
    }
  };

  const openProject = async () => {
    try {
      const picked = await api("/pick_project");
      if (!picked.path) return;
      const p = await api("/open_project", { path: picked.path });
      project.set(p);
      liveStatus.set(`已打开项目 ${p.name}`);
      await refreshBootstrap();
      project.set(p);
    } catch (err) {
      liveStatus.set("打开项目失败: " + String(err));
    }
  };

  const send = async () => {
    const prompt = draft().trim();
    if (!prompt || busy()) return;
    const p = project();
    if (!p) {
      liveStatus.set("请先点击「选择项目」");
      return;
    }
    let modelSpec: { provider: string; id: string } | null = null;
    const mv = model();
    if (mv && mv !== "auto") {
      const idx = mv.indexOf("::");
      if (idx > 0) modelSpec = { provider: mv.slice(0, idx), id: mv.slice(idx + 2) };
    }
    draft.set("");
    currentPrompt.set(prompt);
    busy.set(true);
    transcript.set("");
    events.set([]);
    files.set([]);
    report.set(null);
    runMeta.set(null);
    liveStatus.set("正在启动 Agent…");
    try {
      const res = await api("/run", { workspace: p.root, prompt, model: modelSpec });
      currentRun.set(res.runId);
      selectedRun.set(res.runId);
    } catch (err) {
      busy.set(false);
      liveStatus.set("启动失败: " + String(err));
    }
  };

  const cancel = async () => {
    const rid = currentRun();
    if (!busy() || !rid) return;
    liveStatus.set("正在取消…");
    try {
      await api("/cancel", { run_id: rid });
    } catch (err) {
      liveStatus.set("取消失败: " + String(err));
    }
  };

  const newTask = () => {
    if (busy()) return;
    currentRun.set(null);
    selectedRun.set(null);
    currentPrompt.set("");
    transcript.set("");
    events.set([]);
    files.set([]);
    report.set(null);
    runMeta.set(null);
    liveStatus.set("描述你要完成的任务，发送即可开始");
    nav.set("chat");
  };

  void refreshBootstrap();
  setInterval(() => {
    void (async () => {
      try {
        const live = (await api("/live")).runs || {};
        const rid = currentRun();
        if (rid && live[rid]) {
          transcript.set(live[rid].transcript || "");
          liveStatus.set(live[rid].status || "");
          if (busy() && !live[rid].running) {
            busy.set(false);
            await loadRun(rid);
          }
        }
      } catch {
        // backend may be restarting the agent thread
      }
    })();
  }, 700);

  return {
    projects, runs, models, project, model, draft, busy, currentRun, selectedRun,
    currentPrompt, transcript, liveStatus, events, files, report, runMeta, settingsOpen,
    dataDir, nav,
    refreshBootstrap, loadRun, openProject, send, cancel, newTask,
  };
}

export type AppState = ReturnType<typeof createAppState>;

