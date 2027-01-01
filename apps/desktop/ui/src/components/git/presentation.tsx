import { Text } from "nsh";
import type { GitFileStatus } from "../../types";
import { diffLineClass, parseDiffLines } from "../../lib/diff";
import { relativeTime } from "../../ui/format";
import { t } from "../../i18n";

export function DiffLines(props: { text: () => string }) {
  return (
    <Each of={parseDiffLines(props.text())} key="index">
      {(line) => (
        <Text
          class={"font-mono text-[11px] " + diffLineClass(line().kind)}
          style={{ lineHeight: 17 }}
        >
          {line().text}
        </Text>
      )}
    </Each>
  );
}

export function fileBadge(file: GitFileStatus): string {
  if (file.untracked) return "??";
  if (file.staged && !file.unstaged) return file.index.trim() || file.status.trim();
  if (file.staged && file.unstaged) return file.status.trim();
  return file.worktree.trim() || file.status.trim();
}

export function fileTone(file: GitFileStatus): "success" | "accent" | "warning" | "danger" {
  const label = fileBadge(file);
  if (label.includes("D")) return "danger";
  if (file.untracked) return "success";
  if (file.staged && !file.unstaged) return "accent";
  return "warning";
}

export function commitTime(seconds: number): string {
  return seconds > 0 ? relativeTime(seconds * 1000) : "-";
}

export function severityLabel(sev: string): string {
  if (sev === "high") return t("common.high");
  if (sev === "low") return t("common.low");
  return t("common.medium");
}

export function severityTone(sev: string): "danger" | "warning" | "accent" {
  if (sev === "high") return "danger";
  if (sev === "low") return "accent";
  return "warning";
}
