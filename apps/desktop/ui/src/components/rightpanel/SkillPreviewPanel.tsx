import { computed, Text, View } from "nsh";
import type { AppState } from "../../store";
import { Chip } from "../../ui/primitives";
import { PanelSection, RightPanel } from "./RightPanel";

/** Skills right panel: full content and metadata of the selected skill. */
export function SkillPreviewPanel(props: { state: AppState }) {
  const s = props.state;
  const selected = computed(() => s.skills().find((skill) => skill.id === s.skillsSelectedId()) || null);
  return (
    <RightPanel
      testID="right-panel-skills"
      title="技能内容"
      subtitle={() => (selected() ? selected()!.id : "")}
      onClose={() => s.toggleRightPanel("skills")}
    >
      <If when={selected() === null}>
        <View class="flex-col items-center gap-1.5 px-4 py-8">
          <Text class="text-[12px] text-muted-foreground text-center" style={{ lineHeight: 19 }}>
            在左侧选择一个技能，查看完整内容与适用阶段。
          </Text>
        </View>
      </If>
      <If when={selected() !== null}>
        <View class="flex-col">
          <View class="flex-col gap-1.5 px-3.5 py-3">
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <Text class="font-mono text-[12.5px] text-foreground" style={{ fontWeight: 600 }}>
                {selected()!.id}
              </Text>
              <Text class="text-[11px] text-faint">v{selected()!.version}</Text>
            </View>
            <View class="flex-row items-center gap-1.5 flex-wrap">
              <Chip
                label={selected()!.source === "overlay" ? "数据目录" : "内置"}
                tone={selected()!.source === "overlay" ? "accent" : "default"}
              />
              <If when={selected()!.builtin && selected()!.source === "overlay"}>
                <Chip label="覆盖内置" tone="warning" />
              </If>
              <Chip
                label={selected()!.manual ? `仅手动 · /${selected()!.id}` : "自动"}
                tone={selected()!.manual ? "warning" : "default"}
              />
            </View>
            <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
              {selected()!.description || "（无描述）"}
            </Text>
          </View>

          <PanelSection title="适用">
            <View class="flex-col gap-1">
              <Text class="text-[11.5px] text-muted-foreground">
                阶段：{(selected()!.phases || []).length > 0 ? selected()!.phases.join(", ") : "所有阶段"}
              </Text>
              <Text class="text-[11.5px] text-muted-foreground">
                依赖工具：{(selected()!.requiresTools || []).length > 0 ? selected()!.requiresTools.join(", ") : "无"}
              </Text>
              <Text class="text-[11.5px] text-muted-foreground">
                上下文上限：{selected()!.maxContextTokens} tokens
              </Text>
            </View>
          </PanelSection>

          <PanelSection title="完整内容">
            <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
              <Text class="font-mono text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
                {selected()!.content}
              </Text>
            </View>
          </PanelSection>
        </View>
      </If>
    </RightPanel>
  );
}
