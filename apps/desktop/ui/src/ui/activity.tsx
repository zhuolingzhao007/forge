import { reduceMotion, View } from "nsh";

/** Three staggered pulsing dots shown while an agent is working. */
export function ActivityDots() {
  const dot = (delay: number) => (
    <View
      class="rounded-full bg-primary"
      style={{
        width: 5,
        height: 5,
        animationName: reduceMotion() ? "none" : "pulse",
        animationDuration: "1s",
        animationDelay: delay,
        animationIterationCount: "infinite",
      }}
    />
  );
  return (
    <View class="flex-row items-center gap-[3px]" accessibilityElementsHidden={true}>
      {dot(0)}
      {dot(180)}
      {dot(360)}
    </View>
  );
}
