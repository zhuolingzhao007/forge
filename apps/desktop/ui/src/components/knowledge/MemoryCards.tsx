import { Disclosure } from "../../ui/Disclosure";
import { SwitchView } from "../../ui/MotionView";
import { DETAIL_IN } from "../../ui/motion";
import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import type { AppState } from "../../store";
import type { ExperienceItem, KnowledgeItem } from "../../types";
import { kindLabel, relativeTime } from "../../ui/format";
import { Btn, Chip } from "../../ui/primitives";
import { t, msgKey, type MessageKey } from "../../i18n";

const SOURCE_LABELS: Record<string, MessageKey> = {
  chat: msgKey("common.fromChat"),
  "team-plan": msgKey("mission.fromTeamPlanning"),
  "team-worker": msgKey("mission.fromWorker"),
  "cli-run": msgKey("mission.historicalCliRun"),
};

/** Compiled memory playbook: active revision plus the "curate" action. */
export function PlaybookCard(props: { state: AppState }) {
  const s = props.state;
  const playbook = () => s.memoryPlaybook();
  return (
    <SwitchView identity={playbook()?.revision ?? "empty"} preset={DETAIL_IN} class="flex-col gap-2 rounded-[10px] border border-border bg-surface px-3.5 py-3" testID="memory-playbook-card">
      <View class="flex-row items-center gap-2">
        <View class="text-accent"><Icon name="sparkles" size={14} /></View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{t("knowledge.memoryPlaybook")}</Text>
        <If when={playbook() !== null}>
          <Chip label={`rev ${playbook()!.revision}`} tone="accent" />
          <Text class="text-[11px] text-faint">{t("time.updatedAt", { time: relativeTime(playbook()!.updatedAt) })}</Text>
        </If>
        <View style={{ flex: 1 }} />
        <Btn
          variant="pill"
          disabled={s.knowledgeBusy() || s.project() === null}
          onPress={() => void s.curateMemory()}
          testID="memory-curate"
        >
          <Text class="text-[11.5px]">{s.knowledgeBusy() ? t("status.curating") : t("action.curateMemory")}</Text>
        </Btn>
      </View>
      <If when={s.project() === null}>
        <Text class="text-[12px] text-muted-foreground">{t("knowledge.selectProjectFirstHint")}</Text>
      </If>
      <If when={s.project() !== null && playbook() === null}>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {t("knowledge.noPlaybookHint")}
        </Text>
      </If>
      <If when={playbook() !== null}>
        <View class="flex-col gap-1.5">
          <Text class="text-[11.5px] text-muted-foreground" style={{ lineHeight: 17 }}>
            {t("evolution.compiledMemoryDesc", { count: Array.isArray(playbook()!.sourceIds) ? playbook()!.sourceIds!.length : 0 })}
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
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{t("chat.lastContextInjection")}</Text>
        <View style={{ flex: 1 }} />
        <If when={manifest() !== null}>
          <Text class="text-[11px] text-faint">
            {t("chat.budgetTokensUsage", { used: manifest()!.usedTokens ?? 0, total: manifest()!.budget ?? 0 })}
          </Text>
        </If>
      </View>
      <If when={manifest() === null}>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {t("knowledge.noRecordsDesc")}
        </Text>
      </If>
      <If when={manifest() !== null}>
        <View class="flex-col gap-1.5">
          <Text class="text-[11.5px] text-muted-foreground">
            {SOURCE_LABELS[manifest()!.source || ""] ? t(SOURCE_LABELS[manifest()!.source || ""]) : manifest()!.source || ""}
            {manifest()!.runId ? " · " + t("common.runLabel", { id: String(manifest()!.runId).slice(0, 8) }) : ""}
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
                {t("chat.droppedByBudgetHint")}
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
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>{t("knowledge.repoRulesLabel")}</Text>
        <View style={{ flex: 1 }} />
        <Text class="text-[11px] text-faint">{t("evolution.injectEveryChat")}</Text>
      </View>
      <If when={rows().length === 0}>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>
          {s.project() === null
            ? t("knowledge.selectProjectHint")
            : t("knowledge.memoryFilesMissing")}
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
                {t("common.charsCount", { injected: file().injectedChars, total: file().totalChars })}
              </Text>
              <If when={file().mode === "index_recent"}>
                <Chip label={t("knowledge.indexPlusRecent", { n: String(file().recentEntries ?? 0) })} tone="accent" />
              </If>
              <If when={file().mode !== "index_recent" && file().truncated}>
                <Chip label={t("status.truncated")} tone="warning" />
              </If>
              <Btn variant="pill" onPress={() => toggle(file().name)} testID={"instruction-toggle-" + file().name}>
                <Text class="text-[11px]">{expanded() === file().name ? t("action.collapse") : t("action.viewInjected")}</Text>
              </Btn>
            </View>
            <If when={file().mode === "index_recent"}>
              <Text class="text-[11px] text-faint" style={{ lineHeight: 16 }}>
                {t("knowledge.injectedSummary", { indexed: file().indexedEntries ?? 0, recent: file().recentEntries ?? 0 })}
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
          {t("common.fileTruncatedNote")}
        </Text>
      </If>
      <If when={rows().some((file) => file.mode === "index_recent")}>
        <Text class="text-[11px] text-faint" style={{ lineHeight: 16 }}>
          {t("knowledge.memoryInjectHint")}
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
    <View
      class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID={"knowledge-card-" + item().id}
    >
      <SwitchView identity={item().enabled} preset={DETAIL_IN} class="flex-col gap-1.5">
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <Chip label={kindLabel(item().kind)} tone="accent" />
          <Chip label={item().projectId ? t("project.thisProjectLabel") : t("common.global")} />
          <If when={!item().enabled}>
            <Chip label={t("status.disabledTitle")} tone="warning" />
          </If>
          <Text class="flex-1 text-[13px] text-foreground truncate" style={{ fontWeight: 550 }}>
            {item().title}
          </Text>
          <Text class="text-[11px] text-faint">{relativeTime(item().updatedAt)}</Text>
        </View>
        <Text class="text-[12.5px] text-muted-foreground" style={{ lineHeight: 19 }}>{item().content}</Text>
      </SwitchView>
      <View class="flex-row items-center gap-2">
        <Text class="text-[11px] text-faint flex-1 truncate">
          {t("knowledge.injectedTimesCount", { n: item().appliedCount })}
          {item().citedCount ? " · " + t("knowledge.citedTimes", { n: item().citedCount }) : ""}
          {item().lastAppliedAt ? " · " + t("time.lastTime", { time: relativeTime(item().lastAppliedAt!) }) : ""}
        </Text>
        <Btn variant="pill" onPress={() => props.onEdit(item())} testID={"knowledge-edit-" + item().id}>
          <Text class="text-[11.5px]">{t("action.editTitle")}</Text>
        </Btn>
        <Btn
          variant="pill"
          onPress={() => void s.toggleKnowledge(item().id, !item().enabled)}
          testID={"knowledge-toggle-" + item().id}
        >
          <Text class="text-[11.5px]">{item().enabled ? t("action.disableTitle") : t("action.enable")}</Text>
        </Btn>
        <Btn variant="pill" onPress={() => void s.deleteKnowledge(item().id)} testID={"knowledge-delete-" + item().id}>
          <Text class="text-[11.5px] text-danger">{t("action.delete")}</Text>
        </Btn>
      </View>
    </View>
  );
}

const EXP_STATUS: Record<string, { label: MessageKey; tone: "success" | "accent" | "warning" | "default" }> = {
  active: { label: msgKey("action.enable"), tone: "success" },
  promoted: { label: msgKey("action.enable"), tone: "success" },
  validated: { label: msgKey("status.validated"), tone: "accent" },
  candidate: { label: msgKey("common.candidate"), tone: "accent" },
  deprecated: { label: msgKey("status.disabledTitle"), tone: "warning" },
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
    <View
      class="flex-col gap-1.5 rounded-[10px] border border-border bg-surface px-3.5 py-3"
      testID={"experience-card-" + exp().id}
    >
      <SwitchView identity={exp().status + ":" + exp().policy} preset={DETAIL_IN} class="flex-col gap-1.5">
        <View class="flex-row items-center gap-1.5 flex-wrap">
          <If when={exp().policy === "pinned"}>
            <Chip label={t("evolution.pinnedInjection")} tone="accent" />
          </If>
          <If when={exp().policy === "muted"}>
            <Chip label={t("status.disabledTitle")} tone="warning" />
          </If>
          <If when={exp().policy !== "pinned" && exp().policy !== "muted"}>
            <Chip label={t(experienceStatusMeta(exp().status).label)} tone={experienceStatusMeta(exp().status).tone} />
          </If>
          <Chip label={exp().scope === "project" ? t("project.thisProjectLabel") : t("common.global")} />
          <Text class="flex-1 text-[12.5px] text-foreground truncate" style={{ fontWeight: 550 }}>
            {exp().title}
          </Text>
          <Text class="text-[11px] text-faint">{t("evolution.confidenceLabel", { n: Math.round(exp().confidence * 100) })}</Text>
        </View>
        <Text class="text-[12px] text-muted-foreground" style={{ lineHeight: 18 }}>{exp().rule}</Text>
      </SwitchView>
      <View class="flex-row items-center gap-2">
        <Text class="text-[11px] text-faint flex-1 truncate">
          {t("evolution.occurrenceInjectionStats", { occ: exp().occurrences, inj: exp().appliedCount ?? 0 })}
          {exp().citedCount ? " · " + t("knowledge.citedTimes", { n: exp().citedCount }) : ""}
          {exp().lastAppliedAt ? " · " + t("time.lastTime", { time: relativeTime(exp().lastAppliedAt!) }) : ""}
        </Text>
        <Btn
          variant="pill"
          onPress={() => void s.setExperienceStatus(exp().id, enabled() ? "deprecated" : "active")}
          testID={"experience-toggle-" + exp().id}
        >
          <Text class="text-[11.5px]">{enabled() ? t("action.disableTitle") : t("action.enable")}</Text>
        </Btn>
        <Btn
          variant="pill"
          onPress={() => void s.knowledgeFromExperience(exp().id)}
          testID={"experience-to-knowledge-" + exp().id}
        >
          <Text class="text-[11.5px]">{t("action.saveAsKnowledge")}</Text>
        </Btn>
      </View>
    </View>
  );
}
