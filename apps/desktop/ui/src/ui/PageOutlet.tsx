import { effect, type JSX } from "nsh";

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
  return <Each of={[props.active()]}>{(id) => props.pages[id()].render()}</Each>;
}
