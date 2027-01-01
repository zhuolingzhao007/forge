import { actionEn } from "./en/action";
import { agentLanesEn } from "./en/agentLanes";
import { chatEn } from "./en/chat";
import { commonEn } from "./en/common";
import { composerEn } from "./en/composer";
import { costEn } from "./en/cost";
import { errorEn } from "./en/error";
import { evolutionEn } from "./en/evolution";
import { gitEn } from "./en/git";
import { graphEn } from "./en/graph";
import { knowledgeEn } from "./en/knowledge";
import { labEn } from "./en/lab";
import { missionEn } from "./en/mission";
import { navEn } from "./en/nav";
import { onboardingEn } from "./en/onboarding";
import { orgTeamEn } from "./en/orgTeam";
import { projectEn } from "./en/project";
import { settingsEn } from "./en/settings";
import { skillsEn } from "./en/skills";
import { statusEn } from "./en/status";
import { timeEn } from "./en/time";
import { verifyEn } from "./en/verify";

import type { zh } from "./zh";

export const en: Record<keyof typeof zh, string> = {
  ...actionEn,
  ...agentLanesEn,
  ...chatEn,
  ...commonEn,
  ...composerEn,
  ...costEn,
  ...errorEn,
  ...evolutionEn,
  ...gitEn,
  ...graphEn,
  ...knowledgeEn,
  ...labEn,
  ...missionEn,
  ...navEn,
  ...onboardingEn,
  ...orgTeamEn,
  ...projectEn,
  ...settingsEn,
  ...skillsEn,
  ...statusEn,
  ...timeEn,
  ...verifyEn,
};
