import type { timeZh } from "../zh/time";

export const timeEn: Record<keyof typeof timeZh, string> = {
  "time.daysAgo": "{n}d ago",
  "time.duration": "Duration {d}",
  "time.elapsedValue": "Elapsed {time}",
  "time.hoursAgo": "{n}h ago",
  "time.justNow": "Just now",
  "time.lastTime": "Last {time}",
  "time.minutes": "{n} min",
  "time.minutesAgo": "{n}m ago",
  "time.secondsAgo": "{n}s ago",
  "time.secondsShort": "{n} s",
  "time.updatedAt": "Updated {time}",
};
