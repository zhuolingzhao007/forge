import { Clipboard, colorScheme, Picker, setColorScheme, signal } from "nsh";
import { api } from "./api";
import type {
  AttachmentKind,
  AttachmentMeta,
  ChatAttachment,
  ChatTurn,
  EventItem,
  ExperienceItem,
  FileItem,
  KnowledgeItem,
  LiveRun,
  ModelInfo,
  Project,
  ProviderInfo,
  Report,
  RunDetail,
  RunMeta,
  RunPlan,
  RunRow,
  TeamPlan,
  TeamRunState,
  UiSettings,
  UiTool,
  Usage,
  VerificationItem,
} from "./types";

export type NavPage = "chat" | "runs" | "team" | "verify" | "knowledge";

const DEFAULT_SETTINGS: UiSettings = {
  model: "auto",
  projectId: null,
  approvalPolicy: "allow",
  theme: null,
  teamMaxAgents: 2,
  teamVerifyLevel: "none",
};

const MAX_ATTACHMENTS = 5;
const MAX_ATTACHMENT_BYTES = 4 * 1024 * 1024;
const MAX_ATTACHMENTS_TOTAL = 8 * 1024 * 1024;
let attachmentSeq = 0;

function isVisionImage(mime: string): boolean {
  return mime.startsWith("image/") && !mime.includes("svg");
}

async function fileToBase64(file: File): Promise<string> {
  return Buffer.from(await file.bytes()).toString("base64");
}

function revokePreview(att: ChatAttachment) {
  if (att.previewUrl && att.previewUrl.startsWith("blob:")) {
    try {
      URL.revokeObjectURL(att.previewUrl);
    } catch {
      // the preview is only a convenience; ignore failures
    }
  }
}

/** Accepts either a Team page plan or a ProposedPlan from submit_plan and normalizes it. */
export function normalizeTeamPlan(raw: any): TeamPlan | null {
  if (!raw || typeof raw !== "object") return null;
  const source = raw.plan && typeof raw.plan === "object" ? raw.plan : raw;
  const tasksRaw = Array.isArray(source.tasks) ? source.tasks : [];
  const tasks = tasksRaw.map((t: any, i: number) => ({
    id: String(t.id ?? t.localId ?? `task-${i + 1}`),
    objective: String(t.objective ?? ""),
    dependsOn: Array.isArray(t.dependsOn) ? t.dependsOn.map(String) : Array.isArray(t.depends_on) ? t.depends_on.map(String) : [],
    kind: String(t.kind ?? "implement"),
    writeScope: Array.isArray(t.writeScope) ? t.writeScope.map(String) : Array.isArray(t.write_scope) ? t.write_scope.map(String) : [],
    resources: Array.isArray(t.resources) ? t.resources.map(String) : [],
    acceptanceIds: Array.isArray(t.acceptanceIds) ? t.acceptanceIds.map(String) : Array.isArray(t.acceptance_ids) ? t.acceptance_ids.map(String) : [],
  }));
  const acRaw = Array.isArray(source.acceptanceCriteria) ? source.acceptanceCriteria : Array.isArray(source.acceptance_criteria) ? source.acceptance_criteria : [];
  return {
    objective: String(source.objective ?? ""),
    acceptanceCriteria: acRaw.map((a: any) => ({ id: String(a.id ?? ""), description: String(a.description ?? "") })),
    tasks,
  };
}

function emptyTurn(id: string, prompt: string, attachments: AttachmentMeta[] = []): ChatTurn {
  return {
    id,
    prompt,
    runId: null,
    live: true,
    text: "",
    tools: [],
    running: true,
    status: "正在启动 Agent…",
    error: null,
    usage: null,
    elapsedMs: 0,
    files: [],
    diffs: [],
    verification: null,
    report: null,
    plan: null,
    pendingApproval: null,
    attachments,
  };
}

export function turnFromDetail(detail: RunDetail, promptFallback: string): ChatTurn {
  const run = detail.run;
  const tools: UiTool[] = (detail.toolCalls || []).map((c) => ({
    key: c.id,
    name: c.name,
    arg: c.argSummary,
    state: c.success ? "done" : "failed",
    durationMs: c.durationMs,
    output: c.output || "",
    diff: c.diff || "",
    error: c.error || "",
  }));
  const diffs: string[] = [];
  for (const t of tools) {
    if (t.diff && !diffs.includes(t.diff)) diffs.push(t.diff);
  }
  const verification = (detail.verification || []).length > 0
    ? detail.verification[detail.verification.length - 1]
    : null;
  const elapsedMs = run && run.updatedAt && run.createdAt
    ? Math.max(0, run.updatedAt - run.createdAt)
    : (detail.report ? detail.report.wall_time_ms : 0);
  const error = run?.transcriptError || (run?.status === "failed" ? "运行失败，请检查模型与项目配置" : null);
  return {
    id: "run-" + (run?.id || Date.now()),
    prompt: run?.request || promptFallback,
    runId: run?.id || null,
    live: false,
    text: detail.transcript || "",
    tools,
    running: false,
    status: run?.status || "completed",
    error,
    usage: detail.usage || null,
    elapsedMs,
    files: detail.files || [],
    diffs,
    verification,
    report: detail.report || null,
    plan: detail.plan || null,
    pendingApproval: null,
    attachments: detail.attachments || [],
  };
}

export function createAppState() {
  const projects = signal<Project[]>([]);
  const runs = signal<RunRow[]>([]);
  const models = signal<ModelInfo[]>([]);
  const providers = signal<ProviderInfo[]>([]);
  const settings = signal<UiSettings>(DEFAULT_SETTINGS);
  const project = signal<Project | null>(null);
  const model = signal("auto");
  const draft = signal("");
  const busy = signal(false);
  const currentRun = signal<string | null>(null);
  const selectedRun = signal<string | null>(null);
  const threadId = signal<string | null>(null);
  const currentPrompt = signal("");
  const turns = signal<ChatTurn[]>([]);
  const live = signal<LiveRun | null>(null);
  const events = signal<EventItem[]>([]);
  const files = signal<FileItem[]>([]);
  const report = signal<Report | null>(null);
  const verification = signal<VerificationItem[]>([]);
  const plan = signal<RunPlan | null>(null);
  const runMeta = signal<RunMeta | null>(null);
  const usage = signal<Usage | null>(null);
  const settingsOpen = signal(false);
  const dataDir = signal("");
  const appVersion = signal("");
  const piDir = signal("");
  const attachments = signal<ChatAttachment[]>([]);
  const nav = signal<NavPage>("chat");
  const inspectorOpen = signal(true);
  const notice = signal("");
  const backendOk = signal(true);
  const knowledgeItems = signal<KnowledgeItem[]>([]);
  const experiences = signal<ExperienceItem[]>([]);
  const knowledgeBusy = signal(false);
  const verifyBusy = signal(false);
  const verifyResult = signal<VerificationItem | null>(null);
  const expandedTools = signal<Record<string, boolean>>({});
  // Multi-agent team state
  const teamGoal = signal("");
  const teamPlanning = signal(false);
  const teamPlan = signal<TeamPlan | null>(null);
  const teamMaxAgents = signal("2");
  const teamVerifyLevel = signal("none");
  const teamRun = signal<TeamRunState | null>(null);
  const teamRunId = signal<string | null>(null);

  let noticeTimer: number | undefined = undefined;
  const setNotice = (msg: string) => {
    if (noticeTimer !== undefined) clearTimeout(noticeTimer);
    notice.set(msg);
    if (msg !== "") {
      noticeTimer = setTimeout(() => {
        if (notice() === msg) notice.set("");
      }, 6000);
    }
  };

  let bootstrapped = false;
  let turnSeq = 0;
  let finishing = false;
  let teamFinishing = false;
  let polling = false;

  const teamRunning = () => !!(teamRun() && teamRun()!.running);
  const anyBusy = () => busy() || teamRunning();

  const modelSpec = (): { provider: string; id: string } | null => {
    const mv = model();
    if (!mv || mv === "auto") return null;
    const idx = mv.indexOf("::");
    if (idx <= 0) return null;
    return { provider: mv.slice(0, idx), id: mv.slice(idx + 2) };
  };

  const attachmentsTotal = () => attachments().reduce((n, a) => n + a.size, 0);

  const clearAttachments = () => {
    attachments.update((list) => {
      for (const a of list) revokePreview(a);
      return [];
    });
  };

  const removeAttachment = (id: string) => {
    attachments.update((list) => {
      const hit = list.find((a) => a.id === id);
      if (hit) revokePreview(hit);
      return list.filter((a) => a.id !== id);
    });
  };

  const pushAttachment = (att: ChatAttachment): boolean => {
    if (attachments().length >= MAX_ATTACHMENTS) {
      setNotice(`最多添加 ${MAX_ATTACHMENTS} 个附件`);
      revokePreview(att);
      return false;
    }
    if (att.size > MAX_ATTACHMENT_BYTES) {
      setNotice(`${att.name} 超过 4 MB，无法添加`);
      revokePreview(att);
      return false;
    }
    if (attachmentsTotal() + att.size > MAX_ATTACHMENTS_TOTAL) {
      setNotice("附件总大小不能超过 8 MB");
      revokePreview(att);
      return false;
    }
    attachments.update((list) => [...list, att]);
    return true;
  };

  const pickFiles = async () => {
    if (anyBusy()) return;
    try {
      const picked = await Picker.pickFiles({ multiple: true, limit: MAX_ATTACHMENTS, maxSize: MAX_ATTACHMENT_BYTES });
      for (const p of picked) {
        if (p.status !== "read" || !p.file) {
          setNotice(`${p.name} 过大（超过 4 MB），已跳过`);
          continue;
        }
        if (attachments().length >= MAX_ATTACHMENTS) {
          setNotice(`最多添加 ${MAX_ATTACHMENTS} 个附件`);
          break;
        }
        if (attachmentsTotal() + p.size > MAX_ATTACHMENTS_TOTAL) {
          setNotice("附件总大小不能超过 8 MB");
          break;
        }
        const mime = p.type || "application/octet-stream";
        const kind: AttachmentKind = isVisionImage(mime) ? "image" : "file";
        const dataBase64 = await fileToBase64(p.file);
        const previewUrl = kind === "image" ? URL.createObjectURL(p.file) : undefined;
        pushAttachment({
          id: `att-${++attachmentSeq}`,
          name: p.name || `file-${attachmentSeq}`,
          kind,
          mimeType: mime,
          size: p.size,
          dataBase64,
          previewUrl,
        });
      }
    } catch (err) {
      setNotice("选择文件失败: " + String(err));
    }
  };

  const pickImages = async () => {
    if (anyBusy()) return;
    try {
      const picked = await Picker.pickImages({ multiple: true, limit: MAX_ATTACHMENTS, maxDimension: 1600, quality: 0.8 });
      for (const img of picked) {
        const file = img.file;
        if (attachments().length >= MAX_ATTACHMENTS) {
          setNotice(`最多添加 ${MAX_ATTACHMENTS} 个附件`);
          break;
        }
        if (file.size > MAX_ATTACHMENT_BYTES) {
          setNotice(`${file.name || "图片"} 超过 4 MB，已跳过`);
          continue;
        }
        if (attachmentsTotal() + file.size > MAX_ATTACHMENTS_TOTAL) {
          setNotice("附件总大小不能超过 8 MB");
          break;
        }
        const dataBase64 = await fileToBase64(file);
        const previewUrl = URL.createObjectURL(file);
        pushAttachment({
          id: `att-${++attachmentSeq}`,
          name: file.name || `image-${attachmentSeq}.png`,
          kind: "image",
          mimeType: file.type || "image/png",
          size: file.size,
          dataBase64,
          previewUrl,
        });
      }
    } catch (err) {
      setNotice("选择图片失败: " + String(err));
    }
  };

  const pasteImage = async () => {
    if (anyBusy()) return;
    try {
      const img = await Clipboard.readImage();
      if (!img) {
        setNotice("剪贴板里没有图片");
        return;
      }
      if (attachments().length >= MAX_ATTACHMENTS) {
        setNotice(`最多添加 ${MAX_ATTACHMENTS} 个附件`);
        return;
      }
      const res = await fetch(img.url);
      const bytes = new Uint8Array(await res.arrayBuffer());
      if (bytes.byteLength > MAX_ATTACHMENT_BYTES) {
        setNotice("剪贴板图片超过 4 MB，无法添加");
        return;
      }
      if (attachmentsTotal() + bytes.byteLength > MAX_ATTACHMENTS_TOTAL) {
        setNotice("附件总大小不能超过 8 MB");
        return;
      }
      const mime = res.headers.get("content-type") || "image/png";
      pushAttachment({
        id: `att-${++attachmentSeq}`,
        name: `clipboard-${attachmentSeq}.png`,
        kind: "image",
        mimeType: mime,
        size: bytes.byteLength,
        dataBase64: Buffer.from(bytes).toString("base64"),
        previewUrl: img.url,
      });
    } catch (err) {
      setNotice("读取剪贴板图片失败: " + String(err));
    }
  };

  const filteredRuns = () => {
    const p = project();
    if (!p) return runs();
    return runs().filter((r) => r.projectId === p.id);
  };

  const resetThread = () => {
    currentRun.set(null);
    selectedRun.set(null);
    threadId.set(null);
    currentPrompt.set("");
    turns.set([]);
    live.set(null);
    events.set([]);
    files.set([]);
    report.set(null);
    verification.set([]);
    plan.set(null);
    runMeta.set(null);
    usage.set(null);
    verifyResult.set(null);
  };

  const applyDetail = (detail: RunDetail) => {
    events.set(detail.events || []);
    files.set(detail.files || []);
    report.set(detail.report || null);
    verification.set(detail.verification || []);
    plan.set(detail.plan || null);
    runMeta.set(detail.run || null);
    usage.set(detail.usage || null);
  };

  const resetTeam = () => {
    teamGoal.set("");
    teamPlanning.set(false);
    teamPlan.set(null);
    teamRun.set(null);
    teamRunId.set(null);
  };

  const refreshBootstrap = async () => {
    try {
      const data = await api("/bootstrap");
      const nextProjects: Project[] = data.projects || [];
      projects.set(nextProjects);
      runs.set(data.runs || []);
      models.set(data.models || []);
      providers.set(data.providers || []);
      dataDir.set(data.dataDir || "");
      appVersion.set(data.appVersion || "");
      piDir.set(data.piDir || "");
      backendOk.set(true);
      const nextSettings: UiSettings = { ...DEFAULT_SETTINGS, ...(data.settings || {}) };
      settings.set(nextSettings);
      if (!bootstrapped) {
        bootstrapped = true;
        model.set(nextSettings.model || "auto");
        teamMaxAgents.set(String(nextSettings.teamMaxAgents || 2));
        teamVerifyLevel.set(nextSettings.teamVerifyLevel || "none");
        if (nextSettings.theme === "light" || nextSettings.theme === "dark") {
          setColorScheme(nextSettings.theme);
        }
        const saved = nextProjects.find((p) => p.id === nextSettings.projectId);
        if (saved) {
          project.set(saved);
        } else if (nextProjects.length > 0) {
          project.set(nextProjects[0]);
        }
      } else {
        const cur = project();
        const fresh = cur ? nextProjects.find((p) => p.id === cur.id) : undefined;
        if (fresh) project.set(fresh);
      }
      const liveMap = data.live || {};
      const rid = currentRun();
      if (rid && liveMap[rid]) {
        live.set(liveMap[rid] as LiveRun);
      }
    } catch (err) {
      backendOk.set(false);
      setNotice("连接后端失败: " + String(err));
    }
  };

  const saveSettings = async (patch: {
    model?: string;
    approvalPolicy?: string;
    theme?: string;
    projectId?: string;
    teamMaxAgents?: number;
    teamVerifyLevel?: string;
  }) => {
    try {
      const data = await api("/settings", patch);
      if (data.settings) {
        const next: UiSettings = { ...DEFAULT_SETTINGS, ...data.settings };
        settings.set(next);
        if (patch.model !== undefined) model.set(next.model || "auto");
        if (patch.teamMaxAgents !== undefined) teamMaxAgents.set(String(next.teamMaxAgents || 2));
        if (patch.teamVerifyLevel !== undefined) teamVerifyLevel.set(next.teamVerifyLevel || "none");
        if (patch.theme === "light" || patch.theme === "dark") setColorScheme(patch.theme);
      }
    } catch (err) {
      setNotice("保存设置失败: " + String(err));
    }
  };

  const openPath = async (path: string): Promise<string | null> => {
    if (!path) return "路径为空";
    try {
      await api("/open_path", { path });
      return null;
    } catch (err) {
      return String(err);
    }
  };

  const refreshModels = async () => {
    await refreshBootstrap();
    setNotice(`已重新读取模型列表（${models().length} 个）`);
  };

  const setModel = (value: string) => {
    model.set(value);
    settings.update((s) => ({ ...s, model: value }));
    void saveSettings({ model: value });
  };

  const loadRun = async (runId: string) => {
    if (anyBusy()) return;
    selectedRun.set(runId);
    nav.set("chat");
    live.set(null);
    try {
      const detail = (await api("/events", { run_id: runId })) as RunDetail;
      if (detail.team) {
        teamRun.set(detail.team);
        teamRunId.set(runId);
        applyDetail(detail);
        currentRun.set(runId);
        currentPrompt.set(detail.run?.request || "");
        turns.set([]);
        threadId.set(null);
        nav.set("team");
        setNotice("");
        return;
      }
      teamRun.set(null);
      teamRunId.set(null);
      const turn = turnFromDetail(detail, "");
      turns.set([turn]);
      applyDetail(detail);
      currentRun.set(runId);
      currentPrompt.set(turn.prompt);
      threadId.set(detail.threadId || runId);
      setNotice("");
    } catch (err) {
      setNotice("读取运行失败: " + String(err));
    }
  };

  const selectProject = (p: Project) => {
    if (anyBusy()) return;
    project.set(p);
    resetThread();
    resetTeam();
    clearAttachments();
    void saveSettings({ projectId: p.id });
    setNotice("");
  };

  const openProject = async () => {
    if (anyBusy()) return;
    try {
      const picked = await api("/pick_project");
      if (!picked.path) return;
      const p = (await api("/open_project", { path: picked.path })) as Project;
      project.set(p);
      resetThread();
      resetTeam();
      clearAttachments();
      await refreshBootstrap();
      setNotice(`已打开项目 ${p.name}`);
    } catch (err) {
      setNotice("打开项目失败: " + String(err));
    }
  };

  const finishRun = async (rid: string) => {
    if (finishing) return;
    finishing = true;
    try {
      const detail = (await api("/events", { run_id: rid })) as RunDetail;
      const fallbackPrompt = currentPrompt();
      const turn = turnFromDetail(detail, fallbackPrompt);
      turns.update((list) => {
        const idx = list.map((t) => t.live).lastIndexOf(true);
        if (idx >= 0) {
          const copy = list.slice();
          copy[idx] = turn;
          return copy;
        }
        return list.concat([turn]);
      });
      applyDetail(detail);
      threadId.set(detail.threadId || threadId() || rid);
      live.set(null);
      busy.set(false);
      try {
        const data = await api("/bootstrap");
        if (data.runs) runs.set(data.runs);
        if (data.projects) projects.set(data.projects);
      } catch {
        // the run itself is finished; a stale list refreshes on the next action
      }
    } catch (err) {
      live.set(null);
      busy.set(false);
      turns.update((list) => {
        const copy = list.slice();
        const idx = copy.map((t) => t.live).lastIndexOf(true);
        if (idx >= 0) {
          copy[idx] = { ...copy[idx], live: false, running: false, status: "failed", error: "读取运行结果失败: " + String(err) };
        }
        return copy;
      });
    } finally {
      finishing = false;
    }
  };

  const finishTeamRun = async (rid: string) => {
    if (teamFinishing) return;
    teamFinishing = true;
    try {
      const detail = (await api("/events", { run_id: rid })) as RunDetail;
      if (detail.team) teamRun.set(detail.team);
      applyDetail(detail);
      if (!teamRunId()) teamRunId.set(rid);
      if (notice() === "正在停止团队…") setNotice("");
      try {
        const data = await api("/bootstrap");
        if (data.runs) runs.set(data.runs);
        if (data.projects) projects.set(data.projects);
      } catch {
        // the run itself is finished; a stale list refreshes on the next action
      }
    } catch (err) {
      setNotice("读取团队结果失败: " + String(err));
    } finally {
      teamFinishing = false;
    }
  };

  const pollLive = async () => {
    if ((!busy() && !teamRunning()) || polling) return;
    polling = true;
    try {
      const data = await api("/live");
      if (busy() && currentRun()) {
        const rid = currentRun() as string;
        const lv = (data.runs || {})[rid] as LiveRun | undefined;
        if (lv) {
          live.set(lv);
          if (!lv.running) await finishRun(rid);
        }
      }
      const trid = teamRunId() || (teamRun() ? teamRun()!.runId : null);
      if (trid) {
        const tv = (data.teams || {})[trid] as TeamRunState | undefined;
        if (tv) {
          teamRun.set(tv);
          if (!tv.running) await finishTeamRun(trid);
        }
      }
    } catch {
      // backend may be restarting the agent thread
    } finally {
      polling = false;
    }
  };

  const generateTeamPlan = async () => {
    const p = project();
    if (!p) {
      setNotice("请先点击顶部项目选择打开一个项目");
      return;
    }
    const goal = teamGoal().trim();
    if (!goal) {
      setNotice("请描述要用团队完成的目标");
      return;
    }
    if (teamPlanning()) return;
    teamPlanning.set(true);
    setNotice("");
    try {
      const res = await api("/team/plan", { workspace: p.root, prompt: goal, model: modelSpec() });
      const plan = normalizeTeamPlan(res.plan);
      if (!plan || plan.tasks.length === 0) {
        setNotice("规划结果没有有效任务，请重试");
      } else {
        teamPlan.set(plan);
        teamRun.set(null);
        teamRunId.set(null);
        selectedRun.set(null);
        setNotice("团队计划已生成，可审阅后启动");
        nav.set("team");
      }
    } catch (err) {
      setNotice("生成计划失败: " + String(err));
    } finally {
      teamPlanning.set(false);
    }
  };

  const usePlanForTeam = (runPlan: RunPlan | TeamPlan | null) => {
    const plan = normalizeTeamPlan(runPlan);
    if (!plan || plan.tasks.length === 0) {
      setNotice("这个计划里没有可执行的任务");
      return;
    }
    teamPlan.set(plan);
    teamRun.set(null);
    teamRunId.set(null);
    nav.set("team");
    setNotice(`已载入 ${plan.tasks.length} 个任务的计划，可调整参数后启动团队`);
  };

  const startTeam = async () => {
    const p = project();
    const draftPlan = teamPlan();
    if (!p) {
      setNotice("请先点击顶部项目选择打开一个项目");
      return;
    }
    if (!draftPlan || draftPlan.tasks.length === 0) {
      setNotice("请先生成或编辑团队计划");
      return;
    }
    if (teamRunning()) return;
    setNotice("");
    try {
      const res = await api("/team/start", {
        workspace: p.root,
        plan: draftPlan,
        maxAgents: Number(teamMaxAgents()) || 2,
        verifyLevel: teamVerifyLevel() === "none" ? null : teamVerifyLevel(),
        model: modelSpec(),
      });
      teamRunId.set(res.runId);
      teamRun.set(res.team as TeamRunState);
      selectedRun.set(res.runId);
      currentRun.set(null);
      live.set(null);
      turns.set([]);
      events.set([]);
      files.set([]);
      report.set(null);
      verification.set([]);
      plan.set(null);
      runMeta.set(null);
      usage.set(null);
      verifyResult.set(null);
      runs.update((list) => [
        {
          id: res.runId,
          projectId: p.id,
          project: p.name,
          status: "executing",
          strategy: res.strategy || "parallel",
          request: res.request || `团队任务：${draftPlan.objective || "团队任务"}`,
          createdAt: Date.now(),
        },
        ...list,
      ]);
      nav.set("team");
      void pollLive();
    } catch (err) {
      setNotice("启动团队失败: " + String(err));
    }
  };

  const cancelTeam = async () => {
    const rid = teamRunId() || (teamRun() ? teamRun()!.runId : null);
    if (!rid) return;
    setNotice("正在停止团队…");
    try {
      await api("/cancel", { run_id: rid });
    } catch (err) {
      setNotice("停止失败: " + String(err));
    }
  };

  const resetTeamForm = () => {
    if (teamRunning()) return;
    resetTeam();
    selectedRun.set(null);
    currentRun.set(null);
    live.set(null);
    turns.set([]);
    events.set([]);
    files.set([]);
    report.set(null);
    verification.set([]);
    plan.set(null);
    runMeta.set(null);
    usage.set(null);
    nav.set("team");
    setNotice("");
  };

  const send = async (override?: string) => {
    const text = (override ?? draft()).trim();
    const pendingAtts = attachments();
    const prompt = text || (pendingAtts.length > 0 ? "请查看并处理我上传的附件" : "");
    if (!prompt || busy()) return;
    if (teamRunning()) {
      setNotice("团队任务正在执行，请等待完成或先停止团队");
      return;
    }
    const p = project();
    if (!p) {
      setNotice("请先点击顶部项目选择打开一个项目");
      return;
    }
    const tid = threadId();
    const turnId = "turn-" + Date.now() + "-" + (++turnSeq);
    draft.set("");
    currentPrompt.set(prompt);
    busy.set(true);
    finishing = false;
    currentRun.set(null);
    live.set(null);
    setNotice("");
    events.set([]);
    files.set([]);
    report.set(null);
    verification.set([]);
    verifyResult.set(null);
    plan.set(null);
    runMeta.set(null);
    usage.set(null);
    turns.update((list) => [
      ...list,
      emptyTurn(
        turnId,
        prompt,
        pendingAtts.map((a) => ({ name: a.name, kind: a.kind, mimeType: a.mimeType, size: a.size }))
      ),
    ]);
    try {
      const res = await api("/run", {
        workspace: p.root,
        prompt,
        model: modelSpec(),
        threadId: tid || undefined,
        attachments: pendingAtts.map((a) => ({
          name: a.name,
          kind: a.kind,
          mimeType: a.mimeType,
          size: a.size,
          dataBase64: a.dataBase64,
        })),
      });
      currentRun.set(res.runId);
      selectedRun.set(res.runId);
      threadId.set(res.threadId);
      clearAttachments();
      runs.update((list) => [
        {
          id: res.runId,
          projectId: p.id,
          project: p.name,
          status: "executing",
          strategy: "focused",
          request: prompt,
          createdAt: Date.now(),
        },
        ...list,
      ]);
      turns.update((list) => list.map((t) => (t.id === turnId ? { ...t, runId: res.runId } : t)));
      void pollLive();
    } catch (err) {
      live.set(null);
      busy.set(false);
      if (text) draft.set(text);
      turns.update((list) =>
        list.map((t) =>
          t.id === turnId ? { ...t, live: false, running: false, status: "failed", error: "启动失败: " + String(err) } : t
        )
      );
    }
  };

  const retry = (prompt: string) => {
    void send(prompt);
  };

  const cancel = async () => {
    const rid = currentRun();
    if (!busy() || !rid) return;
    setNotice("正在取消…");
    try {
      await api("/cancel", { run_id: rid });
    } catch (err) {
      setNotice("取消失败: " + String(err));
    }
  };

  const approve = async (id: string, allow: boolean) => {
    try {
      await api("/approve", { id, allow });
      live.update((lv) => (lv && lv.pendingApproval && lv.pendingApproval.id === id ? { ...lv, pendingApproval: null } : lv));
      teamRun.update((tr) => {
        if (!tr) return tr;
        return {
          ...tr,
          tasks: tr.tasks.map((t) => {
            const rest = (t.pendingApprovals || []).filter((p) => p.id !== id);
            return {
              ...t,
              pendingApprovals: rest,
              status: t.status === "waiting_approval" && rest.length === 0 ? "running" : t.status,
            };
          }),
        };
      });
    } catch (err) {
      setNotice("审批失败: " + String(err));
    }
  };

  const newTask = () => {
    if (anyBusy()) return;
    if (!teamRunning()) {
      teamRun.set(null);
      teamRunId.set(null);
    }
    resetThread();
    clearAttachments();
    draft.set("");
    nav.set("chat");
    setNotice("描述你要完成的任务，发送即可开始");
  };

  const selectNav = (id: NavPage) => {
    nav.set(id);
    if (id === "knowledge") void loadKnowledge();
  };

  const loadKnowledge = async () => {
    try {
      const p = project();
      const data = await api("/knowledge", { project_id: p ? p.id : undefined });
      knowledgeItems.set(data.items || []);
      experiences.set(data.experiences || []);
    } catch (err) {
      setNotice("读取知识库失败: " + String(err));
    }
  };

  const addKnowledge = async (kind: string, title: string, content: string): Promise<boolean> => {
    if (!title.trim() || !content.trim()) {
      setNotice("标题和内容不能为空");
      return false;
    }
    knowledgeBusy.set(true);
    try {
      const p = project();
      await api("/knowledge_add", { project_id: p ? p.id : undefined, kind, title, content });
      await loadKnowledge();
      setNotice("已添加到知识库");
      return true;
    } catch (err) {
      setNotice("添加知识失败: " + String(err));
      return false;
    } finally {
      knowledgeBusy.set(false);
    }
  };

  const runVerify = async (level: string) => {
    const p = project();
    if (!p || verifyBusy()) return;
    verifyBusy.set(true);
    setNotice("");
    try {
      const res = await api("/verify", { workspace: p.root, run_id: selectedRun() || "", level });
      const result = res.result || {};
      const item: VerificationItem = {
        outcome: result.outcome || "inconclusive",
        level: res.level || String(result.executed_level || level).toUpperCase(),
        result,
      };
      verification.update((list) => [...list, item]);
      verifyResult.set(item);
      turns.update((list) => {
        const copy = list.slice();
        const idx = copy.length - 1;
        if (idx >= 0) copy[idx] = { ...copy[idx], verification: item };
        return copy;
      });
    } catch (err) {
      setNotice("验证失败: " + String(err));
    } finally {
      verifyBusy.set(false);
    }
  };

  void refreshBootstrap();
  setInterval(() => {
    void pollLive();
  }, 260);

  return {
    projects, runs, models, providers, settings, project, model, draft, busy, currentRun, selectedRun,
    threadId, currentPrompt, turns, live, events, files, report, verification, plan, runMeta, usage,
    settingsOpen, dataDir, appVersion, piDir, attachments, nav, inspectorOpen, notice, backendOk,
    knowledgeItems, experiences, knowledgeBusy, verifyBusy, verifyResult, expandedTools,
    teamGoal, teamPlanning, teamPlan, teamMaxAgents, teamVerifyLevel, teamRun, teamRunId,
    teamRunning, anyBusy, generateTeamPlan, usePlanForTeam, startTeam, cancelTeam, resetTeamForm,
    filteredRuns, modelSpec, refreshBootstrap, saveSettings, setModel, loadRun, selectProject, openProject,
    pickFiles, pickImages, pasteImage, removeAttachment, openPath, refreshModels,
    send, retry, cancel, approve, newTask, selectNav, loadKnowledge, addKnowledge, runVerify,
    toggleTheme: () => {
      const next = colorScheme() === "dark" ? "light" : "dark";
      setColorScheme(next);
      void saveSettings({ theme: next });
    },
  };
}

export type AppState = ReturnType<typeof createAppState>;
