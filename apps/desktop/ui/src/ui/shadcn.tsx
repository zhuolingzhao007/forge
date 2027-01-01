import { reduceMotion, Text, token, View } from "nsh";
import { MOTION } from "./motion";
import type { JSX, ViewStyle } from "nsh";
import {
  Badge as ShBadge,
  Button as ShButton,
  Empty,
  EmptyContent,
  EmptyDescription,
  EmptyHeader,
  EmptyMedia,
  EmptyTitle,
  Separator,
  SidebarMenuButton as ShSidebarMenuButton,
} from "nsh-shadcn";
import type { ButtonProps, SidebarMenuButtonProps } from "nsh-shadcn";
import { Icon } from "ui-native";
import { COLOR_MOTION_CLASS, CONTROL_MOTION_CLASS } from "./motion";
import { t } from "../i18n";

/** The shared shadcn action surface; semantic button variants build on this. */
export function Button(props: ButtonProps) {
  return <ShButton {...props} class={CONTROL_MOTION_CLASS + " " + (props.class || "")} />;
}

export function SidebarMenuButton(props: SidebarMenuButtonProps) {
  return <ShSidebarMenuButton {...props} class={COLOR_MOTION_CLASS + " " + (props.class || "")} />;
}

// Structural primitives keep shadcn's native behavior and the app's single import boundary.
export {
  Badge, Card, Kbd, Item, ItemContent, ItemDescription, ItemMedia, ItemTitle, Separator,
  Breadcrumb, BreadcrumbItem, BreadcrumbLink, BreadcrumbList, BreadcrumbPage, BreadcrumbSeparator,
  InputGroup, InputGroupAddon, InputGroupInput,
  Sidebar, SidebarContent, SidebarFooter, SidebarGroup, SidebarGroupContent,
  SidebarGroupLabel, SidebarHeader, SidebarMenu, SidebarMenuAction, SidebarMenuItem,
  SidebarSeparator,
} from "nsh-shadcn";

/**
 * Forge UI design system — Linear/Raycast-inspired desktop workbench built on `nsh-shadcn`.
 *
 * Style principles:
 * - Neutral graphite surfaces with hairline borders; Brand accent reserved for active/running states.
 * - Consistent 8–12px radii, compact 12px/12.5px metadata, 13px titles, and zero heavy drop shadows.
 * - All components are thin, typed wrappers over `nsh-shadcn` native primitives.
 */

export type Tone = "neutral" | "brand" | "success" | "warning" | "danger";

function toneStyle(tone: Tone): { bg: string; fg: string; border?: string } {
  switch (tone) {
    case "brand": return { bg: token("accent-weak"), fg: token("accent") };
    case "success": return { bg: token("success-weak"), fg: token("success") };
    case "warning": return { bg: token("warning-weak"), fg: token("warning") };
    case "danger": return { bg: token("danger-weak"), fg: token("danger") };
    default: return { bg: token("surface-2"), fg: token("muted-foreground"), border: token("border") };
  }
}

/** Semantic status badge with soft tinted surface (shadcn Badge under the hood). */
export function StatusBadge(props: {
  label: string;
  tone?: Tone;
  dot?: boolean;
  icon?: string;
  testID?: string;
}) {
  const t = () => toneStyle(props.tone || "neutral");
  return (
    <View
      testID={props.testID}
      class="flex-row items-center gap-1.5 rounded-[6px] px-[7px] py-[2px]"
      style={{
        flexShrink: 0,
        backgroundColor: t().bg,
        borderWidth: t().border ? 1 : 0,
        borderColor: t().border || "transparent",
        transitionProperty: "background-color, border-color",
        transitionDuration: reduceMotion() ? 0 : MOTION.fast,
      }}
    >
      {props.dot ? (
        <View style={{ width: 6, height: 6, borderRadius: 3, backgroundColor: t().fg, flexShrink: 0 }} />
      ) : null}
      {props.icon ? (
        <View style={{ flexShrink: 0 }}>
          <Icon name={props.icon} size={11} />
        </View>
      ) : null}
      <Text
        class="text-[11px] whitespace-nowrap"
        style={{ color: t().fg, fontWeight: 500, lineHeight: 16, transitionProperty: "color", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}
      >
        {props.label}
      </Text>
    </View>
  );
}

/** Bordered surface card with shadcn header/content/footer slots. */
export function SurfaceCard(props: {
  title?: string;
  subtitle?: string;
  action?: JSX.Element;
  icon?: string;
  footer?: JSX.Element;
  compact?: boolean;
  flush?: boolean;
  children?: JSX.Element;
  testID?: string;
  class?: string;
  style?: ViewStyle;
}) {
  return (
    <View
      testID={props.testID}
      style={props.style}
      class={props.class || "flex-col rounded-[10px] border border-border bg-surface overflow-hidden"}
    >
      <If when={!!props.title || !!props.action}>
        <View class={"flex-row items-center justify-between " + (props.compact ? "px-3.5 py-2.5" : "px-4 py-3")} style={{ gap: 12 }}>
          <View class="flex-col gap-1 flex-1" style={{ minWidth: 0 }}>
            <View class="flex-row items-center gap-2" style={{ minWidth: 0 }}>
              {props.icon ? (
                <View class="text-accent" style={{ flexShrink: 0 }}>
                  <Icon name={props.icon} size={14} />
                </View>
              ) : null}
              <Text class="text-[12.5px] text-foreground truncate" style={{ fontWeight: 600 }}>{props.title || ""}</Text>
            </View>
            {props.subtitle ? (
              <Text class="text-[11.5px] text-muted-foreground truncate" style={{ paddingLeft: props.icon ? 22 : 0 }}>{props.subtitle}</Text>
            ) : null}
          </View>
          {props.action}
        </View>
        <Separator />
      </If>
      <View class={props.flush ? "flex-col" : props.compact ? "flex-col p-3.5" : "flex-col p-4"}>{props.children}</View>
      {props.footer ? (
        <View class="flex-col">
          <Separator />
          <View class="px-4 py-2.5">{props.footer}</View>
        </View>
      ) : null}
    </View>
  );
}

/** Friendly empty state built on shadcn Empty primitives. */
export function EmptyState(props: {
  icon: string;
  title: string;
  description?: string;
  children?: JSX.Element;
  compact?: boolean;
  testID?: string;
}) {
  return (
    <Empty testID={props.testID} class={props.compact ? "py-8" : "py-12"}>
      <EmptyHeader>
        <EmptyMedia variant="icon" class="rounded-[10px] bg-surface-2 border border-border text-muted-foreground">
          <Icon name={props.icon} size={20} />
        </EmptyMedia>
        <EmptyTitle title={props.title} class="text-[14px] text-foreground font-semibold" />
        {props.description ? (
          <EmptyDescription description={props.description} class="text-[12px] text-muted-foreground max-w-[380px]" />
        ) : null}
      </EmptyHeader>
      {props.children ? <EmptyContent>{props.children}</EmptyContent> : null}
    </Empty>
  );
}

export type StageStepItem = {
  id: string;
  label: string;
  status: "passed" | "current" | "pending" | "failed";
};

/** Connected horizontal stage pipeline (Plan → Build → Verify → Deliver) without dangling arrows. */
export function StageStepper(props: { steps: () => StageStepItem[]; testID?: string }) {
  return (
    <View testID={props.testID} class="flex-row items-center" style={{ flexShrink: 0 }}>
      <Each of={props.steps()} key={(s) => s.id}>
        {(s, i) => {
          const tone = () =>
            s().status === "passed"
              ? { bg: token("success-weak"), fg: token("success"), border: "transparent" }
              : s().status === "current"
              ? { bg: token("accent-weak"), fg: token("accent"), border: "transparent" }
              : s().status === "failed"
              ? { bg: token("danger-weak"), fg: token("danger"), border: "transparent" }
              : { bg: "transparent", fg: token("faint"), border: "transparent" };
          return (
            <View class="flex-row items-center" style={{ flexShrink: 0 }}>
              <If when={i() > 0}>
                <View
                  class="mx-1.5"
                  style={{
                    width: 14,
                    height: 1,
                    backgroundColor: s().status === "passed" || s().status === "current" ? token("primary") : token("border"),
                    transitionProperty: "background-color",
                    transitionDuration: reduceMotion() ? 0 : MOTION.fast,
                  }}
                />
              </If>
              <View
                class="flex-row items-center gap-1 rounded-[6px] px-[7px] py-[2px]"
                style={{ backgroundColor: tone().bg, flexShrink: 0, transitionProperty: "background-color", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}
              >
                {s().status === "passed" ? (
                  <View>
                    <Icon name="check" size={10} />
                  </View>
                ) : null}
                {s().status === "current" ? (
                  <View style={{ width: 5, height: 5, borderRadius: 2.5, backgroundColor: tone().fg }} />
                ) : null}
                <Text class="text-[11px] whitespace-nowrap" style={{ color: tone().fg, fontWeight: s().status === "current" ? 600 : 500, transitionProperty: "color", transitionDuration: reduceMotion() ? 0 : MOTION.fast }}>
                  {s().label}
                </Text>
              </View>
            </View>
          );
        }}
      </Each>
    </View>
  );
}

/** Key/value inline metric pill for compact metadata rows. */
export function MetricChip(props: { icon?: string; text: string }) {
  return (
    <View class="flex-row items-center gap-1" style={{ flexShrink: 0 }}>
      {props.icon ? (
        <View class="text-faint">
          <Icon name={props.icon} size={11} />
        </View>
      ) : null}
      <Text class="text-[11px] text-muted-foreground whitespace-nowrap">{props.text}</Text>
    </View>
  );
}

export { ShBadge };
