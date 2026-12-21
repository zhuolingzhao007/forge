import { api } from "../api";
import { parseModelValue } from "../lib/models";
import { normalizeTeamPlan } from "../lib/teamPlan";
import type { RunDetail, RunPlan, TeamPlan, TeamRunState } from "../types";
import type { StoreCore } from "./core";

type TeamDeps = { requestPoll: () => void; refreshRunLists: () => Promise<void> };

/** Multi-agent team page state transitions and run polling lifecycle. */
export function createTeam(core: StoreCore, deps: TeamDeps) {
  const {
    runs, project, settings, teamGoal, teamPlanning, teamPlan, teamMaxAgents, teamVerifyLevel, teamRun,
    teamRunId, teamApprovalPolicy, selectedRun, nav, notice, setNotice, teamRunning, applyDetail, resetTeam,
    clearRunState,
  } = core;
  const teamModelSpec = () => parseModelValue(settings().model || "auto");

  let teamFinishing = false;

  const generateTeamPlan = async () => {
    const p = project();
    if (!p) {
      setNotice("请先在对话框或顶部选择项目");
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
      const res = await api("/team/plan", { workspace: p.root, prompt: goal, model: teamModelSpec() });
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
    teamApprovalPolicy.set("allow");
    nav.set("team");
    setNotice(`已载入 ${plan.tasks.length} 个任务的计划，可调整参数后启动团队`);
  };

  const startTeam = async () => {
    const p = project();
    const draftPlan = teamPlan();
    if (!p) {
      setNotice("请先在对话框或顶部选择项目");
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
        model: teamModelSpec(),
        approvalPolicy: teamApprovalPolicy(),
      });
      teamRunId.set(res.runId);
      teamRun.set(res.team as TeamRunState);
      clearRunState();
      selectedRun.set(res.runId);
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
      deps.requestPoll();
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
    clearRunState(true);
    selectedRun.set(null);
    nav.set("team");
    setNotice("");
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
      await deps.refreshRunLists();
    } catch (err) {
      setNotice("读取团队结果失败: " + String(err));
    } finally {
      teamFinishing = false;
    }
  };

  return { generateTeamPlan, usePlanForTeam, startTeam, cancelTeam, resetTeamForm, finishTeamRun };
}
