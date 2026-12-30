import { reduceMotion } from "nsh";
import { Dialog as BaseDialog, Popover as BasePopover, type DialogProps, type PopoverProps } from "nsh/base";
import { POPUP_END_CLASS, POPUP_MOTION_CLASS, POPUP_START_CLASS } from "./motion";

// shadcn overlays do not expose the native focus hooks and motion states Forge uses.
export function Dialog(props: Omit<DialogProps, "animation">) {
  return <BaseDialog {...props} animation={reduceMotion() ? "none" : "fade"} />;
}

const EDGE = {
  top: { origin: "origin-bottom", offset: "translate-y-1" },
  bottom: { origin: "origin-top", offset: "-translate-y-1" },
  left: { origin: "origin-right", offset: "translate-x-1" },
  right: { origin: "origin-left", offset: "-translate-x-1" },
};

export function Popover(props: Omit<PopoverProps, "popupStartingClass" | "popupStartingStyle" | "popupEndingClass" | "popupEndingStyle">) {
  const edge = () => EDGE[props.placement ?? "bottom"];
  return (
    <BasePopover
      {...props}
      popupClass={(props.popupClass ?? "bg-surface border border-border rounded-[10px] p-1.5") + " " + POPUP_MOTION_CLASS + " " + edge().origin}
      popupStartingClass={POPUP_START_CLASS + " " + edge().offset}
      popupEndingClass={POPUP_END_CLASS + " " + edge().offset}
    />
  );
}
