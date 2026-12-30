import { Disclosure } from "../../ui/Disclosure";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { ExperienceItem, KnowledgeItem } from "../../types";
import { kindLabel, relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";

const SOURCE_LABELS: Record<string, string> = {
  chat: "来自对话",
  "team-plan": "来自团队规划",
  "team-worker": "来自团队 Worker",
  "cli-run": "历史命令行任务",
};

/** Compiled memory playbook: active revision plus the "curate" action. */
export function PlaybookCard(props: { state: AppState }) {
  const s = props.state;
  const playbook = () => s.memoryPlaybook();
  return (
    <SwitchView identity={playbook()?.revision ?? "empty"} preset={DETAIL_IN} class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3" testID="memory-playbook-card">
      <View class="flex-row items-center gap-2">
        <View class="text-accent"><Icon name="sparkles" size={14} /></View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>记忆手册 (Playbook)</Text>
        <If when={playbook() !== null}>
          <Chip label={`rev ${playbook()!.revision}`} tone="accent" />
          <Text class="text-[11px] text-faint">更新于 {relativeTime(playbook()!.updatedAt)}</Text>
        </If>
        <View style={{ flex: 1 }} />
        <Btn
          variant="pill"
          disabled={s.knowledgeBusy() || s.project() === null}
          onPress={() => void s.curateMemory()}
          testID="memory-curate"
        >
          <Text class="text-[11.5px]">{s.knowledgeBusy() ? "整理中…" : "整理记忆"}</Text>
        </Btn>
      </View>
      <If when={s.project() === null}>
        <Text class="text-[12px] text-muted-foreground">先在对话页选择项目，再整理该项目的记忆手册。</Text>
      </If>
      <If when={s.project() !== null && playbook() === null}>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
          还没有生效的记忆手册。点「整理记忆」把启用 / 固定的经验合并去重、压缩成分节的运行手册；生成的候选会进入「进化中心」，审批通过后才生效。
        </Text>
      </If>
      <If when={playbook() !== null}>
        <View class="flex-col gap-1.5">
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            编译自 {Array.isArray(playbook()!.sourceIds) ? playbook()!.sourceIds!.length : 0} 条经验；每次装配上下文时优先注入。原始经验保留在下方，可在进化中心回滚到旧版本。
          </Text>
          <View class="rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <Text class="font-mono text-[11.5px] text-foreground" style={{ lineHeight: 17 }}>
              {playbook()!.content}
            </Text>
          </View>
        </View>
      </If>
    </SwitchView>
  );
}

/** What the last prompt assembly actually injected and what the budget dropped. */
export function ManifestCard(props: { state: AppState }) {
  const s = props.state;
  const manifest = () => s.knowledgeManifest();
  const items = () => (manifest() && manifest()!.items ? manifest()!.items! : []);
  const dropped = () => (manifest() && manifest()!.dropped ? manifest()!.dropped! : []);
  return (
    <SwitchView identity={manifest()?.runId ?? "empty"} preset={DETAIL_IN} class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3" testID="memory-manifest-card">
      <View class="flex-row items-center gap-2">
        <View class="text-accent"><Icon name="cpu" size={14} /></View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>最近一次上下文注入</Text>
        <View style={{ flex: 1 }} />
        <If when={manifest() !== null}>
          <Text class="text-[11px] text-faint">
            预算 {manifest()!.usedTokens ?? 0} / {manifest()!.budget ?? 0} tokens
          </Text>
        </If>
      </View>
      <If when={manifest() === null}>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
          还没有记录。发送一次对话或运行团队任务后，这里会显示实际进入模型上下文的条目与被预算丢弃的内容。
        </Text>
      </If>
      <If when={manifest() !== null}>
        <View class="flex-col gap-1.5">
          <Text class="text-[11.5px] text-muted-foreground">
            {SOURCE_LABELS[manifest()!.source || ""] || manifest()!.source || ""}
            {manifest()!.runId ? " · 运行 " + String(manifest()!.runId).slice(0, 8) : ""}
            {manifest()!.createdAt ? " · " + relativeTime(manifest()!.createdAt!) : ""}
          </Text>
          <If when={items().length > 0}>
            <View class="flex-row flex-wrap gap-1.5">
              <Each of={items()} key={(entry) => entry.kind + ":" + entry.id}>
                {(entry) => (
                  <View class="flex-row items-center gap-1 rounded-[6px] border border-border bg-surface-2 px-2 h-[24px]">
                    <Text class="text-[11px] text-foreground">{entry().id}</Text>
                    <Text class="text-[10px] text-faint">{entry().tokens} tok</Text>
                  </View>
                )}
              </Each>
            </View>
          </If>
          <If when={dropped().length > 0}>
            <View class="flex-col gap-1 rounded-[8px] border border-warning bg-warning-weak px-2.5 py-2">
              <Text class="text-[11px] text-warning" style={{ fontWeight: 600 }}>
                因上下文预算被丢弃（不会进入模型）：
              </Text>
              <Each of={dropped()} key={(entry) => entry.kind + ":" + entry.id}>
                {(entry) => (
                  <Text class="font-mono text-[11px] text-muted-foreground">
                    {entry().kind} · {entry().id} · {entry().tokens} tok
                  </Text>
                )}
              </Each>
            </View>
          </If>
        </View>
      </If>
    </SwitchView>
  );
}

/** Workspace rule files (AGENTS.md / CLAUDE.md / .agent/memory.md) as injected into prompts. */
export function InstructionsCard(props: { state: AppState }) {
  const s = props.state;
  const expanded = signal<string | null>(null);
  const rows = () => s.knowledgeInstructions();
  const toggle = (name: string) => expanded.set(expanded() === name ? null : name);
  return (
    <View class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3" testID="memory-instructions-card">
      <View class="flex-row items-center gap-2">
        <View class="text-accent"><Icon name="book-open" size={14} /></View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>仓库规则（自动读取，只读）</Text>
        <View style={{ flex: 1 }} />
        <Text class="text-[11px] text-faint">每次对话自动注入</Text>
      </View>
      <If when={rows().length === 0}>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {s.project() === null
            ? "先在对话页选择项目，这里会显示该项目的 AGENTS.md / CLAUDE.md / .agent/memory.md。"
            : "项目根目录没有 AGENTS.md / CLAUDE.md / .agent/memory.md。"}
        </Text>
      </If>
      <Each of={rows()} key={(file) => file.name}>
        {(file) => (
          <View class="flex-col gap-1.5 rounded-[8px] border border-border bg-surface-2 px-2.5 py-2">
            <View class="flex-row items-center gap-1.5">
              <Text class="font-mono text-[11.5px] text-foreground flex-1 truncate" style={{ fontWeight: 550 }}>
                {file().name}
              </Text>
              <Text class="text-[11px] text-faint">
                {file().injectedChars} / {file().totalChars} 字
              </Text>
              <If when={file().mode === "index_recent"}>
                <Chip label={"索引 + 最近 " + String(file().recentEntries ?? 0) + " 条"} tone="accent" />
              </If>
              <If when={file().mode !== "index_recent" && file().truncated}>
                <Chip label="已截断" tone="warning" />
              </If>
              <Btn variant="pill" onPress={() => toggle(file().name)} testID={"instruction-toggle-" + file().name}>
                <Text class="text-[11px]">{expanded() === file().name ? "收起" : "查看注入内容"}</Text>
              </Btn>
            </View>
            <If when={file().mode === "index_recent"}>
              <Text class="text-[11px] text-faint" style={{ lineHeight: 16 }}>
                已注入 {file().indexedEntries ?? 0} 条索引摘要 + 最近 {file().recentEntries ?? 0} 条全文；旧条目按需用
                read_file 或 @.agent/memory.md 读取。
              </Text>
            </If>
            <Disclosure open={expanded() === file().name} content={<View class="rounded-[6px] border border-border bg-surface px-2 py-1.5">
                <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>
                  {file().injectedContent}
                </Text>
              </View>} />
          </View>
        )}
      </Each>
      <If when={rows().some((file) => file.mode === "head_tail")}>
        <Text class="text-[11px] text-warning" style={{ lineHeight: 16 }}>
          有文件超过单文件 8000 字上限，已保留开头与最新末尾内容；完整内容仍以仓库文件为准。
        </Text>
      </If>
      <If when={rows().some((file) => file.mode === "index_recent")}>
        <Text class="text-[11px] text-faint" style={{ lineHeight: 16 }}>
          `.agent/memory.md` 超长时按「索引摘要 + 最近条目全文」注入；需要旧条目时 Agent 会用 read_file 读取该文件，也可以在消息里输入 @.agent/memory.md 引用。
        </Text>
      </If>
    </View>
  );
}

export function KnowledgeCard(props: {
  state: AppState;
  item: () => KnowledgeItem;
  onEdit: (item: KnowledgeItem) => void;
}) {
  const s = props.state;
  const item = () => props.item();
  return (
    <SwitchView identity={item().enabled} preset={DETAIL_IN}
      class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID={"knowledge-card-" + item().id}
    >
      <View class="flex-row items-center gap-1.5 flex-wrap">
        <Chip label={kindLabel(item().kind)} tone="accent" />
        <Chip label={item().projectId ? "本项目" : "全局"} />
        <If when={!item().enabled}>
          <Chip label="已停用" tone="warning" />
        </If>
        <Text class="flex-1 text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>
          {item().title}
        </Text>
        <Text class="text-[11px] text-faint">{relativeTime(item().updatedAt)}</Text>
      </View>
      <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>{item().content}</Text>
      <View class="flex-row items-center gap-2">
        <Text class="text-[11px] text-faint flex-1 truncate">
          已注入 {item().appliedCount} 次
          {item().citedCount ? ` · 引用 ${item().citedCount} 次` : ""}
          {item().lastAppliedAt ? " · 最近 " + relativeTime(item().lastAppliedAt!) : ""}
        </Text>
        <Btn variant="pill" onPress={() => props.onEdit(item())} testID={"knowledge-edit-" + item().id}>
          <Text class="text-[11.5px]">编辑</Text>
        </Btn>
        <Btn
          variant="pill"
          onPress={() => void s.toggleKnowledge(item().id, !item().enabled)}
          testID={"knowledge-toggle-" + item().id}
        >
          <Text class="text-[11.5px]">{item().enabled ? "停用" : "启用"}</Text>
        </Btn>
        <Btn variant="pill" onPress={() => void s.deleteKnowledge(item().id)} testID={"knowledge-delete-" + item().id}>
          <Text class="text-[11.5px] text-danger">删除</Text>
        </Btn>
      </View>
    </SwitchView>
  );
}

const EXP_STATUS: Record<string, { label: string; tone: "success" | "accent" | "warning" | "default" }> = {
  active: { label: "启用", tone: "success" },
  promoted: { label: "启用", tone: "success" },
  validated: { label: "已验证", tone: "accent" },
  candidate: { label: "候选", tone: "accent" },
  deprecated: { label: "已停用", tone: "warning" },
};

export function experienceStatusMeta(status: string) {
  return EXP_STATUS[status] || { label: status, tone: "default" as const };
}

export function isEnabledExperience(status: string): boolean {
  return status === "active" || status === "promoted";
}

export function ExperienceCard(props: { state: AppState; item: () => ExperienceItem }) {
  const s = props.state;
  const exp = () => props.item();
  const enabled = () =>
    exp().policy === "pinned" || (exp().policy !== "muted" && isEnabledExperience(exp().status));
  return (
    <SwitchView identity={exp().status + ":" + exp().policy} preset={DETAIL_IN}
      class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID={"experience-card-" + exp().id}
    >
      <View class="flex-row items-center gap-1.5 flex-wrap">
        <If when={exp().policy === "pinned"}>
          <Chip label="固定注入" tone="accent" />
        </If>
        <If when={exp().policy === "muted"}>
          <Chip label="已停用" tone="warning" />
        </If>
        <If when={exp().policy !== "pinned" && exp().policy !== "muted"}>
          <Chip label={experienceStatusMeta(exp().status).label} tone={experienceStatusMeta(exp().status).tone} />
        </If>
        <Chip label={exp().scope === "project" ? "本项目" : "全局"} />
        <Text class="flex-1 text-[12.5px] text-foreground truncate" style={{ fontWeight: 550 }}>
          {exp().title}
        </Text>
        <Text class="text-[11px] text-faint">置信 {Math.round(exp().confidence * 100)}%</Text>
      </View>
      <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>{exp().rule}</Text>
      <View class="flex-row items-center gap-2">
        <Text class="text-[11px] text-faint flex-1 truncate">
          出现 {exp().occurrences} 次 · 已注入 {exp().appliedCount ?? 0} 次
          {exp().citedCount ? ` · 引用 ${exp().citedCount} 次` : ""}
          {exp().lastAppliedAt ? " · 最近 " + relativeTime(exp().lastAppliedAt!) : ""}
        </Text>
        <Btn
          variant="pill"
          onPress={() => void s.setExperienceStatus(exp().id, enabled() ? "deprecated" : "active")}
          testID={"experience-toggle-" + exp().id}
        >
          <Text class="text-[11.5px]">{enabled() ? "停用" : "启用"}</Text>
        </Btn>
        <Btn
          variant="pill"
          onPress={() => void s.knowledgeFromExperience(exp().id)}
          testID={"experience-to-knowledge-" + exp().id}
        >
          <Text class="text-[11.5px]">沉淀为知识</Text>
        </Btn>
      </View>
    </SwitchView>
  );
}
