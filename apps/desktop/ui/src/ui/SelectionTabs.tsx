import { Tab, Tabs, type TabProps, type TabsProps } from "nsh/base";
import { COLOR_MOTION_CLASS } from "./motion";

// shadcn's tabs do not expose the native spring indicator or retained tab content.
export function SelectionTabs(props: TabsProps) {
  return <Tabs {...props}
    class={(props.orientation === "vertical" ? "flex-col" : "flex-row") + " relative " + (props.class ?? "")}
    indicatorClass={(props.orientation === "vertical" ? "inset-x-0" : "inset-y-0") + " rounded-[7px] bg-accent-weak " + (props.indicatorClass ?? "")}
  />;
}

export function SelectionTab(props: TabProps) {
  return <Tab {...props} class={"flex-row items-center gap-1.5 rounded-[7px] px-2 py-1.5 text-muted-foreground selected:text-accent disabled:opacity-40 " + COLOR_MOTION_CLASS + " " + (props.class ?? "")} />;
}
