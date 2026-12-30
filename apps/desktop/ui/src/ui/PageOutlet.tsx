import { effect, type JSX } from "nsh";
import { RISE_IN } from "./motion";
import { EntryView } from "./MotionView";

export type Page = {
  render: () => JSX.Element;
  load?: () => Promise<void>;
  reloadOn?: () => unknown;
};

export function PageOutlet<Id extends string>(props: {
  active: () => Id;
  pages: Record<Id, Page>;
  visible?: () => boolean;
}) {
  effect(() => {
    if (props.visible && !props.visible()) return;
    const id = props.active();
    const { load, reloadOn } = props.pages[id];
    if (!load) return;
    const key = reloadOn?.();
    // Defer signal writes and keep the loader's own reads out of the effect.
    const timer = setTimeout(() => {
      if (props.active() === id && (!props.visible || props.visible()) && key === reloadOn?.()) void load();
    }, 0);
    return () => clearTimeout(timer);
  });

  // Each keys the single mounted page by ID, disposing its local state on navigation.
  return (
    <Each of={[props.active()]}>
      {(id) => (
        <EntryView preset={RISE_IN} class="flex-1 flex-col" style={{ minWidth: 0, minHeight: 0 }} testID={"page-outlet-" + id()}>
          {props.pages[id()].render()}
        </EntryView>
      )}
    </Each>
  );
}
