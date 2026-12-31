import { AnimatedIcon, EntryView, SwitchView } from "../ui/MotionView";
import { CARD_IN, DETAIL_IN } from "../ui/motion";
import { signal, Text, View } from "nsh";
import { Icon } from "ui-native";
import { VERIFY_LEVELS } from "../lib/options";
import { VERIFY_RULES_NOTE } from "../lib/teamConcepts";
import type { AppState } from "../store";
import type { VerificationItem } from "../types";
import { formatDuration, outcomeLabel } from "../ui/format";
import { PageHeader, PageScroll, PageView } from "../ui/page";
import { Disclosure } from "../ui/Disclosure";
import { Btn, Chip } from "../ui/primitives";
import { TeamConceptsPopover } from "./mission/TeamConceptsPopover";
import { t } from "../i18n";

function ResultCard(props: { item: () => VerificationItem }) {
  const checks = () => props.item().result?.checks ?? [];
  const missing = () => props.item().result?.missing_checks ?? [];
  const cls = () => {
    if (props.item().outcome === "passed") return "text-success";
    if (props.item().outcome === "failed") return "text-danger";
    return "text-warning";
  };
  const tone = () => {
    if (props.item().outcome === "passed") return "success" as const;
    if (props.item().outcome === "failed") return "danger" as const;
    return "warning" as const;
  };
  return (
    <SwitchView identity={props.item().outcome + ":" + checks().map((check) => check.check_id + ":" + check.outcome).join("|")} preset={DETAIL_IN} testID={"verify-result-" + props.item().level} class="flex-col rounded-[10px] border border-border bg-surface overflow-hidden">
      <View class="flex-row items-center gap-2 border-b border-border px-3.5 py-2.5">
        <View class={cls()}>
          <AnimatedIcon identity={props.item().outcome} name={props.item().outcome === "passed" ? "circle-check" : props.item().outcome === "failed" ? "circle-alert" : "clock"} size={15} />
        </View>
        <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
          {t("verify.levelLabelLabel", { level: props.item().level })}{outcomeLabel(props.item().outcome)}
        </Text>
        <View class="flex-1" />
        <If when={props.item().result?.cached === true}>
          <Chip label={t("status.cacheHit")} />
        </If>
        <Text class="text-[11.5px] text-muted-foreground">
          {props.item().result ? formatDuration(props.item().result?.duration_ms || 0) : ""}
        </Text>
      </View>
      <View class="flex-col gap-1 px-3.5 py-2.5">
        <Each of={checks()} key={(c) => c.check_id}>
          {(check) => (
            <View class="flex-col gap-1 py-1">
              <View class="flex-row items-center justify-between gap-2">
                <Text class="text-[12.5px] text-foreground flex-1 truncate">
                  {check().kind} · {check().check_id}
                </Text>
                <Text
                  class={"text-[12px] " + (check().outcome === "passed" ? "text-success" : check().outcome === "failed" ? "text-danger" : "text-warning")}
                  style={{ fontWeight: 550 }}
                >
                  {outcomeLabel(check().outcome)} · {formatDuration(check().duration_ms)}
                </Text>
              </View>
              <Disclosure open={check().outcome !== "passed" && ((check().stderr_tail || "") !== "" || (check().stdout_tail || "") !== "" || !!check().error)} content={<View class="flex-col">
                <View class="rounded-[6px] bg-surface-2 px-2.5 py-2">
                  <Text class="font-mono text-[11px] text-muted-foreground" style={{ lineHeight: 16.5 }}>
                    {[check().error || "", check().stderr_tail || "", check().stdout_tail || ""].filter((x) => x !== "").join("\n")}
                  </Text>
                </View>
              </View>} />
            </View>
          )}
        </Each>
        <If when={checks().length === 0}>
          <Text class="text-[12px] text-muted-foreground">{props.item().result ? t("verify.noCommandsFoundExecutable") : t("verify.detailsUnavailable")}</Text>
        </If>
        <If when={missing().length > 0}>
          <View class="flex-row items-center justify-between gap-2 pt-1">
            <Text class="text-[12px] text-muted-foreground">{t("status.notRunLabel")}</Text>
            <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>
              {missing().join(", ")}
            </Text>
          </View>
        </If>
      </View>
    </SwitchView>
  );
}

export function VerifyView(props: { state: Pick<AppState, "project" | "runVerify" | "selectedRun" | "verification" | "verifyBusy"> }) {
  const s = props.state;
  const level = signal("L2");
  const levelShortTitle = () => {
    const found = VERIFY_LEVELS.find((l) => l.value === level());
    return found ? t(found.shortTitle) : "";
  };
  return (
    <PageView>
      <PageHeader title={t("verify.title")}>
        <If when={s.selectedRun() !== null}>
          <Text class="text-[11.5px] text-muted-foreground">Run {s.selectedRun()!.slice(0, 8)}</Text>
        </If>
      </PageHeader>
      <PageScroll gap={12}>
          <If when={s.project() === null}>
            <View class="items-center pt-16">
              <Text class="text-[15px] text-foreground" style={{ fontWeight: 600 }}>{t("project.noProjectOpenTitle")}</Text>
              <Text class="text-[13px] text-muted-foreground pt-1.5">{t("verify.selectProjectHint")}</Text>
            </View>
          </If>
          <If when={s.project() !== null}>
            <View class="flex-col gap-3 rounded-[10px] border border-border bg-surface px-3.5 py-3">
              <View class="flex-row items-center justify-between gap-3">
                <View class="flex-col gap-0.5 flex-1" style={{ minWidth: 0 }}>
                  <Text class="text-[13px] text-foreground" style={{ fontWeight: 600 }}>
                    {t("common.project")} {s.project()!.name}
                  </Text>
                  <Text class="text-[11.5px] text-muted-foreground truncate">
                    {level()} · {levelShortTitle()} · {t("verify.tomlCommandsHintUses")}
                  </Text>
                </View>
                <View class="flex-row items-center gap-2" style={{ flexShrink: 0 }}>
                  <TeamConceptsPopover triggerTestID="verify-guide-trigger" triggerLabel={t("graph.legend")} initialTab="verify" />
                  <Btn
                    variant="primary"
                    disabled={s.verifyBusy()}
                    onPress={() => void s.runVerify(level())}
                    testID="run-verify"
                    style={{ flexShrink: 0 }}
                  >
                    <If when={s.verifyBusy()}>
                      <View class="animate-spin text-primary-foreground motion-reduce:animate-none">
                        <Icon name="loader-circle" size={13} />
                      </View>
                    </If>
                    <Text class="text-[12.5px] text-primary-foreground" style={{ fontWeight: 550 }}>
                      {s.verifyBusy() ? t("status.verifyingTitle") : t("action.runVerification")}
                    </Text>
                  </Btn>
                </View>
              </View>
              <View class="flex-row items-center gap-1.5 flex-wrap">
                <Each of={VERIFY_LEVELS} key={(l) => l.value}>
                  {(l) => (
                    <Btn
                      variant="pill"
                      class={level() === l().value ? "bg-accent-weak border-accent-weak text-accent" : ""}
                      onPress={() => level.set(l().value)}
                      accessibilityLabel={t("verify.levelLabelVerification", { v: l().value })}
                      testID={"verify-level-pill-" + l().value}
                    >
                      <Text class="text-[12px] text-foreground" style={{ fontWeight: 550 }}>{l().value}</Text>
                    </Btn>
                  )}
                </Each>
              </View>
              <SwitchView identity={level()} preset={DETAIL_IN} class="flex-col gap-1 border-t border-border pt-2.5" testID="verify-level-guide-list">
                <Each of={VERIFY_LEVELS} key={(l) => l.value}>
                  {(l) => (
                    <Btn
                      variant="item"
                      active={level() === l().value}
                      onPress={() => level.set(l().value)}
                      accessibilityLabel={t("verify.selectLevelAria", { v: l().value })}
                      testID={"verify-level-row-" + l().value}
                      class="h-auto items-start justify-start gap-2.5 rounded-[8px] px-2.5 py-2"
                    >
                      <View
                        class={"items-center justify-center rounded-[6px] " + (level() === l().value ? "bg-surface" : "bg-surface-2")}
                        style={{ width: 32, height: 24, flexShrink: 0, marginTop: 1 }}
                      >
                        <Text class={"text-[12px] " + (level() === l().value ? "text-accent" : "text-foreground")} style={{ fontWeight: 650 }}>{l().value}</Text>
                      </View>
                      <View class="flex-1 flex-col gap-[2px]" style={{ minWidth: 0 }}>
                        <View class="flex-row items-center gap-2 flex-wrap">
                          <Text class="text-[12px] text-foreground" style={{ fontWeight: 600 }}>{t(l().shortTitle)}</Text>
                          <Text class="font-mono text-[10.5px] text-faint">{l().cap}</Text>
                        </View>
                        <Text class="text-[11px] text-muted-foreground" style={{ lineHeight: 16 }}>{t(l().desc)}</Text>
                      </View>
                    </Btn>
                  )}
                </Each>
                <Text class="text-[11px] text-muted-foreground px-2.5 pt-2" style={{ lineHeight: 17 }}>{t(VERIFY_RULES_NOTE)}</Text>
              </SwitchView>
            </View>

            <If when={s.verification().length === 0}>
              <EntryView preset={CARD_IN} class="flex-col items-center gap-2 pt-10 px-4">
                <View class="text-faint">
                  <Icon name="circle-check" size={28} />
                </View>
                <Text class="text-[13px] text-muted-foreground text-center" style={{ lineHeight: 21 }}>
                  {t("verify.noResultsHint")}
                </Text>
              </EntryView>
            </If>
            <Each of={s.verification()} key="index">
              {(item) => <ResultCard item={() => item()} />}
            </Each>
          </If>
      </PageScroll>
    </PageView>
  );
}
