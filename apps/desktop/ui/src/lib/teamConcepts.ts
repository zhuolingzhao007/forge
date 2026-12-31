/**
 * Single source of truth for Team (Mission) concepts that are easy to confuse:
 * - Pipeline templates (流程模板: quick / standard / full / bugfix / refactor) — which stages run.
 * - Confirmation mode (确认频率: key / auto / strict) & Autonomy (自治度 L0–L4) — how much runs without human gates.
 * - Verification levels (验证等级 L1–L5) — which VerificationEngine capability checks run; and task verifyLevel notes.
 *
 * All descriptions are verified against crates/forge-mission (pipeline.rs, service.rs, plan.rs, redteam.rs, learning.rs),
 * crates/forge-verification and crates/forge-provider-sdk.
 */
import { t, msgKey, type MessageKey } from "../i18n";

export type PipelineGuideItem = {
  id: string;
  label: MessageKey;
  summary: MessageKey;
  flow: MessageKey;
  bestFor: MessageKey;
};

export type LocalizedPipelineGuideItem = { id: string; label: string; summary: string; flow: string; bestFor: string };

export const PIPELINE_GUIDE: PipelineGuideItem[] = [
  {
    id: "quick",
    label: msgKey("common.quick"),
    summary: msgKey("mission.quickTemplateDesc"),
    flow: msgKey("mission.planExecuteDeliver"),
    bestFor: msgKey("mission.smallTaskDesc"),
  },
  {
    id: "standard",
    label: msgKey("common.standard"),
    summary: msgKey("settings.generalFlowDesc"),
    flow: msgKey("mission.planExecuteFlow"),
    bestFor: msgKey("mission.mediumTaskDesc"),
  },
  {
    id: "full",
    label: msgKey("common.full"),
    summary: msgKey("mission.fullPipelineDesc"),
    flow: msgKey("mission.pipelineStagesFlow"),
    bestFor: msgKey("mission.complexTaskDesc"),
  },
  {
    id: "bugfix",
    label: msgKey("common.bugfix"),
    summary: msgKey("mission.bugfixTemplateDesc"),
    flow: msgKey("mission.reproPlanExecVerify"),
    bestFor: msgKey("mission.bugfixDesc"),
  },
  {
    id: "refactor",
    label: msgKey("common.refactor"),
    summary: msgKey("mission.refactorTemplateDesc"),
    flow: msgKey("mission.workflowStagesFlow"),
    bestFor: msgKey("evolution.refactorDesc"),
  },
];

export function pipelineGuide(id: string): LocalizedPipelineGuideItem {
  const item = PIPELINE_GUIDE.find((p) => p.id === id) || PIPELINE_GUIDE[1];
  return { ...item, label: t(item.label), summary: t(item.summary), flow: t(item.flow), bestFor: t(item.bestFor) };
}

export type ConfirmModeGuideItem = {
  value: "auto" | "key" | "strict";
  title: MessageKey;
  badge?: MessageKey;
  autoLevel: number;
  desc: MessageKey;
};

export const CONFIRM_MODE_GUIDE: ConfirmModeGuideItem[] = [
  {
    value: "key",
    title: msgKey("mission.keyCheckpoints"),
    badge: msgKey("common.recommended"),
    autoLevel: 1,
    desc: msgKey("mission.approvalFlowDesc"),
  },
  {
    value: "auto",
    title: msgKey("settings.fullAuto"),
    badge: msgKey("settings.handsFreeMode"),
    autoLevel: 3,
    desc: msgKey("settings.handsFreeDesc"),
  },
  {
    value: "strict",
    title: msgKey("common.stepByStep"),
    autoLevel: 0,
    desc: msgKey("mission.manualGatesDesc"),
  },
];

export type AutonomyGuideItem = {
  level: number;
  title: MessageKey;
  summary: MessageKey;
};

export type LocalizedAutonomyGuideItem = { level: number; title: string; summary: string };

export const AUTONOMY_GUIDE: AutonomyGuideItem[] = [
  {
    level: 0,
    title: msgKey("settings.autonomy.l0Label"),
    summary: msgKey("settings.approvalStepByStepDesc"),
  },
  {
    level: 1,
    title: msgKey("mission.l1Autonomy"),
    summary: msgKey("settings.approvalCheckpointDesc"),
  },
  {
    level: 2,
    title: msgKey("evolution.autonomyL2"),
    summary: msgKey("settings.autonomy.l3AddedDesc"),
  },
  {
    level: 3,
    title: msgKey("mission.autonomyL3Label"),
    summary: msgKey("settings.autonomyFullDesc"),
  },
  {
    level: 4,
    title: msgKey("settings.autonomy.l4Label"),
    summary: msgKey("settings.autonomy.l4Desc"),
  },
];

export function autonomyGuide(level: number): LocalizedAutonomyGuideItem {
  const item = AUTONOMY_GUIDE.find((a) => a.level === level) || AUTONOMY_GUIDE[0];
  return { ...item, title: t(item.title), summary: t(item.summary) };
}

export function autonomyShortLabel(level: number): string {
  return t("mission.autonomyLevelLabel", { level });
}

/** Short note shown under task-card verifyLevel chips. */
export const TASK_VERIFY_NOTE_SHORT =
  msgKey("verify.levelsLongDesc");

export const GATE_FLOW_NOTE =
  msgKey("mission.stageGateDesc");

export const REDTEAM_GATE_NOTE =
  msgKey("mission.redteamReviewDesc");

export const VERIFY_RULES_NOTE =
  msgKey("verify.commandsRulesDesc");
