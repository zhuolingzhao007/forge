import { signal, Text, View } from "nsh";
import { contextSavedRatio, formatBytes } from "../../lib/settings";
import type { AppState } from "../../store";
import { Btn, Chip, Switch } from "../../ui/primitives";
import { GroupSection, InlineAlert, InlineConfirm, SettingRow, SettingsPage } from "./parts";

export function ContextTab(props: { s: AppState }) {
  const s = props.s;
  const confirmPurge = signal(false);

  const statCells = () => {
    const st = s.contextIndexStats();
    return [
      { label: "已索引来源", value: String(st?.sourceCount || 0) },
      { label: "分块数量", value: String(st?.chunkCount || 0) },
      { label: "索引原文体积", value: formatBytes(st?.indexedBytes || 0) },
      { label: "预览代替全文比例", value: contextSavedRatio(st?.indexedBytes || 0, st?.returnedBytes || 0) },
    ];
  };

  return (
    <SettingsPage
      title="上下文与索引"
      description="Context Mode、当前项目的本地索引与相关配置入口。"
      saving={s.settingsSaving()}
      error={s.settingsSaveError()}
      onDismissError={s.clearSettingsSaveError}
    >
      <GroupSection title="Context Mode" icon="layers">
        <SettingRow
          label="启用 Context Mode（全局）"
          description="开启后模型获得 ctx_* 工具：大文件与超长输出写入本地索引，只看预览并按需搜索。"
        >
          <Switch
            checked={s.settings().contextMode}
            onChange={(v) => void s.saveSettings({ contextMode: v })}
            label="启用 Context Mode（全局）"
            testID="settings-context-mode"
          />
        </SettingRow>
        <SettingRow
          label="当前状态与作用范围"
          description="适用于普通对话和团队任务。"
          divided
        >
          <Chip
            label={s.settings().contextMode ? "已开启" : "已关闭"}
            tone={s.settings().contextMode ? "accent" : "default"}
          />
        </SettingRow>
      </GroupSection>

      <GroupSection
        title="当前项目的 Context Mode 索引"
        icon="database"
        action={
          <If when={!!s.contextIndexStats()?.projectName}>
            <Chip label={s.contextIndexStats()!.projectName!} />
          </If>
        }
        footnote="此处统计工具输出和文件文本分块。代码图的覆盖范围与重建入口在项目选择器的「项目初始化」中。"
      >
        <View class="flex-row border-b border-border">
          <Each of={statCells()} key={(c) => c.label}>
            {(c, i) => (
              <View
                class={"flex-1 flex-col gap-[2px] px-3 py-3" + (i() > 0 ? " border-l border-border" : "")}
                style={{ minWidth: 0 }}
              >
                <Text class="text-[11px] text-muted-foreground">{c().label}</Text>
                <Text class="text-[16px] text-foreground tabular-nums" style={{ fontWeight: 650 }}>{c().value}</Text>
              </View>
            )}
          </Each>
        </View>
        <SettingRow
          label={s.contextIndexStats()?.hasProject === false ? "尚未打开项目" : "本地检索索引"}
          description={s.contextIndexStats()?.hasProject === false ? "打开项目后可查看和清理该项目的 Context Mode 索引。" : "只清理本项目的检索索引缓存。"}
        >
          <If
            when={confirmPurge()}
            else={
              <Btn
                variant="pill"
                disabled={!s.contextIndexStats()?.hasProject || (s.contextIndexStats()?.sourceCount || 0) === 0 || s.contextIndexBusy()}
                onPress={() => confirmPurge.set(true)}
                testID="context-purge-index"
              >
                <Text class="text-[12px] text-danger">{s.contextIndexBusy() ? "清理中…" : "清空 Context Mode 索引"}</Text>
              </Btn>
            }
          >
            <InlineConfirm
              prompt="确认清空此项目的 Context Mode 索引？"
              confirmLabel="确认清空"
              busy={s.contextIndexBusy()}
              onCancel={() => confirmPurge.set(false)}
              onConfirm={() => {
                void s.purgeContextIndex().then(() => confirmPurge.set(false));
              }}
              testIDPrefix="context-purge"
            />
          </If>
        </SettingRow>
      </GroupSection>
      <If when={s.contextIndexError() !== ""}>
        <InlineAlert tone="danger" text={s.contextIndexError()} />
      </If>

      <GroupSection title="相关配置入口" icon="book-open">
        <SettingRow label="记忆与经验" description="仓库规则注入、项目知识、自动经验与 Playbook 在「项目记忆」分区统一管理。">
          <Btn
            variant="pill"
            onPress={() => s.settingsSection.set("memory")}
            testID="context-goto-knowledge"
          >
            <Text class="text-[12px] text-foreground">项目记忆</Text>
          </Btn>
        </SettingRow>
        <SettingRow label="技能（Skills）" description="内置与自定义技能的触发阶段、工具需求与手动 / 命令在「技能」分区编辑。" divided>
          <Btn
            variant="pill"
            onPress={() => s.settingsSection.set("skills")}
            testID="context-goto-skills"
          >
            <Text class="text-[12px] text-foreground">技能</Text>
          </Btn>
        </SettingRow>
        <SettingRow label="上下文预算与自动精简" description="全局上下文预算（context_policy）由「进化中心」评审晋升后生效，避免绕过治理直改。" divided>
          <Btn
            variant="pill"
            onPress={() => s.settingsSection.set("evolution")}
            testID="context-goto-evolution"
          >
            <Text class="text-[12px] text-foreground">进化中心</Text>
          </Btn>
        </SettingRow>
      </GroupSection>
    </SettingsPage>
  );
}
