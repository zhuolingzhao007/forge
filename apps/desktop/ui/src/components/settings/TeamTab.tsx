import { Text, View } from "nsh";
import { MAX_AGENTS_OPTIONS, MISSION_CONFIRM_MODE_OPTIONS } from "../../lib/settings";
import type { AppState } from "../../store";
import { Btn, ChoiceGroup, SegmentedChoice } from "../../ui/primitives";
import { GroupSection, SettingRow, SettingsPage } from "./parts";
import { TeamConceptsPopover } from "../mission/TeamConceptsPopover";

export function TeamTab(props: { s: AppState }) {
  const s = props.s;
  return (
    <SettingsPage
      title="团队"
      description="新建团队任务（Mission）的默认确认模式与并发上限。"
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection
        title="默认确认模式"
        icon="shield-check"
        footnote="作用于新建团队任务（Mission）。正在运行的团队任务可在团队页顶部的确认模式菜单中单独调整，不会改写这里的默认值。"
      >
        <ChoiceGroup
          options={MISSION_CONFIRM_MODE_OPTIONS}
          value={s.settings().missionConfirmMode || "key"}
          onChange={(v) => void s.saveSettings({ missionConfirmMode: v })}
          label="默认确认模式"
          testIDPrefix="settings-mission-mode"
        />
      </GroupSection>

      <GroupSection
        title="并行执行"
        icon="users"
        footnote="写入范围重叠的任务仍由调度器自动串行化，不会因并行上限而冲突写同一文件。"
      >
        <SettingRow label="默认最大并行 Agent 数" description="同时运行的实现成员上限（policy.maxAgents，范围 1–16）。">
          <SegmentedChoice
            options={MAX_AGENTS_OPTIONS}
            value={String(s.settings().defaultMaxAgents || 3)}
            onChange={(v) => void s.saveSettings({ defaultMaxAgents: Number(v) })}
            label="默认最大并行 Agent 数"
            testIDPrefix="settings-max-agents"
          />
        </SettingRow>
      </GroupSection>

      <GroupSection title="模型与项目级配置" icon="cpu">
        <SettingRow
          label="团队使用的默认模型与思考程度"
          description={`跟随「模型」默认：${s.settings().model || "auto"} · ${s.settings().thinkingLevel || "medium"}`}
        >
          <Btn variant="pill" onPress={() => s.settingsSection.set("models")} testID="team-goto-models">
            <Text class="text-[12px] text-foreground">前往模型设置</Text>
          </Btn>
        </SettingRow>
        <SettingRow
          label="项目级团队配置"
          description=".agent/project.toml 中定义验证命令（[[commands]]）、模型分层（[[models]]）与只读参考目录。"
          divided
        >
          <Btn
            variant="pill"
            disabled={!s.project() || s.projectOverview()?.phase === "unavailable"}
            onPress={() => void s.openPath(s.project()!.root)}
            testID="team-open-project"
          >
            <Text class="text-[12px] text-foreground">打开项目目录</Text>
          </Btn>
        </SettingRow>
      </GroupSection>

      <GroupSection title="概念说明" icon="book-open">
        <SettingRow
          label="流程模板、自治度与验证等级"
          description="区分「快速/标准/完整」模板、列表里的「自治 L0–L4」与「验证 L1–L5」各自的含义。"
        >
          <TeamConceptsPopover triggerTestID="settings-team-concepts-trigger" triggerLabel="查看说明" />
        </SettingRow>
      </GroupSection>
    </SettingsPage>
  );
}
