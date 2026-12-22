import { describe, expect, test } from "nsh/test";
import {
  approvalPolicyLabel,
  depTone,
  formatBytes,
  formatCost,
  formatDuration,
  formatTokens,
  isActiveStatus,
  kindLabel,
  modelLabel,
  outcomeLabel,
  relativeTime,
  shortPath,
  statusLabel,
  statusTone,
  strategyLabel,
  teamTaskLabel,
  teamTaskTone,
  thinkingLevelLabel,
  toolIcon,
  toolLabel,
} from "../../src/ui/format";
import type { ModelInfo } from "../../src/types";

describe("format helpers", () => {
  test("relativeTime buckets minutes, hours and days", () => {
    const now = Date.now();
    expect(relativeTime(now)).toBe("刚刚");
    expect(relativeTime(now - 59_000)).toBe("刚刚");
    expect(relativeTime(now + 10_000)).toBe("刚刚");
    expect(relativeTime(now - 60_000)).toBe("1 分钟前");
    expect(relativeTime(now - 59 * 60_000)).toBe("59 分钟前");
    expect(relativeTime(now - 60 * 60_000)).toBe("1 小时前");
    expect(relativeTime(now - 23 * 3600_000)).toBe("23 小时前");
    expect(relativeTime(now - 24 * 3600_000)).toBe("1 天前");
    expect(relativeTime(now - 3 * 24 * 3600_000)).toBe("3 天前");
  });

  test("formatDuration covers ms, seconds and minutes", () => {
    expect(formatDuration(0)).toBe("—");
    expect(formatDuration(-1)).toBe("—");
    expect(formatDuration(123)).toBe("123ms");
    expect(formatDuration(1234)).toBe("1.2s");
    expect(formatDuration(59_500)).toBe("59.5s");
    expect(formatDuration(60_000)).toBe("1m 0s");
    expect(formatDuration(95_000)).toBe("1m 35s");
  });

  test("formatTokens and formatCost handle empty and scale suffixes", () => {
    expect(formatTokens(0)).toBe("—");
    expect(formatTokens(-3)).toBe("—");
    expect(formatTokens(942)).toBe("942");
    expect(formatTokens(1500)).toBe("1.5K");
    expect(formatTokens(1_234_567)).toBe("1.23M");
    expect(formatCost(0)).toBe("—");
    expect(formatCost(0.0012)).toBe("$0.0012");
    expect(formatCost(0.5)).toBe("$0.50");
  });

  test("formatBytes picks unit and precision", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(20_480)).toBe("20 KB");
    expect(formatBytes(1572864)).toBe("1.5 MB");
  });

  test("status label and tone cover active, terminal and fallback statuses", () => {
    expect(statusLabel("completed")).toBe("已完成");
    expect(statusLabel("failed")).toBe("失败");
    expect(statusLabel("cancelled")).toBe("已取消");
    expect(statusLabel("executing")).toBe("执行中");
    expect(statusLabel("running")).toBe("执行中");
    expect(statusLabel("waiting_approval")).toBe("待审批");
    expect(statusLabel("created")).toBe("等待");
    expect(statusLabel("")).toBe("就绪");
    expect(statusLabel("unknown_status")).toBe("unknown_status");
    expect(statusTone("completed")).toBe("success");
    expect(statusTone("failed")).toBe("danger");
    expect(statusTone("verifying")).toBe("accent");
    expect(statusTone("paused")).toBe("warning");
    expect(statusTone("whatever")).toBe("default");
    expect(isActiveStatus("executing")).toBe(true);
    expect(isActiveStatus("reviewing")).toBe(true);
    expect(isActiveStatus("completed")).toBe(false);
  });

  test("outcome and tool labels map known names", () => {
    expect(outcomeLabel("passed")).toBe("通过");
    expect(outcomeLabel("blocked")).toBe("阻塞");
    expect(outcomeLabel("not_run")).toBe("未运行");
    expect(outcomeLabel("custom")).toBe("custom");
    expect(toolLabel("read_ranges")).toBe("读取");
    expect(toolLabel("replace_symbol_body")).toBe("编辑");
    expect(toolLabel("run_command")).toBe("运行命令");
    expect(toolLabel("ctx_search")).toBe("搜索索引");
    expect(toolLabel("unknown_tool")).toBe("");
    expect(toolIcon("search_code")).toBe("search");
    expect(toolIcon("edit_file")).toBe("square-pen");
    expect(toolIcon("ctx_index")).toBe("database");
    expect(toolIcon("unknown_tool")).toBe("terminal");
    expect(kindLabel("fact")).toBe("事实");
    expect(kindLabel("pitfall")).toBe("坑");
    expect(kindLabel("custom")).toBe("custom");
  });

  test("shortPath abbreviates macOS user home paths only", () => {
    expect(shortPath("/Users/alice/projects/forge")).toBe("~/projects/forge");
    expect(shortPath("/Users/alice")).toBe("/Users/alice");
    expect(shortPath("/tmp/forge")).toBe("/tmp/forge");
    expect(shortPath("C:\\work")).toBe("C:\\work");
  });

  test("model, strategy and policy labels", () => {
    expect(strategyLabel("focused")).toBe("Focused");
    expect(strategyLabel("")).toBe("");
    const models = [{ provider: "magpie", id: "flash" } as ModelInfo];
    expect(modelLabel("auto", models)).toBe("Auto · 首个可用");
    expect(modelLabel("", models)).toBe("Auto · 首个可用");
    expect(modelLabel("magpie::flash", models)).toBe("magpie / flash");
    expect(modelLabel("other::m", models)).toBe("other / m");
    expect(modelLabel("raw", models)).toBe("raw");
    expect(approvalPolicyLabel("ask")).toBe("每次写入前询问");
    expect(approvalPolicyLabel("readonly")).toBe("只读模式");
    expect(approvalPolicyLabel(undefined)).toBe("项目内自动允许写入");
    expect(thinkingLevelLabel("high")).toBe("高");
    expect(thinkingLevelLabel("nope")).toBe("中");
    expect(thinkingLevelLabel(undefined)).toBe("中");
  });

  test("team task labels and tones", () => {
    expect(teamTaskLabel("pending")).toBe("等待中");
    expect(teamTaskLabel("waiting_resources")).toBe("等待中");
    expect(teamTaskLabel("running")).toBe("执行中");
    expect(teamTaskLabel("succeeded")).toBe("已完成");
    expect(teamTaskLabel("blocked")).toBe("已阻塞");
    expect(teamTaskLabel("")).toBe("等待中");
    expect(teamTaskLabel("other")).toBe("other");
    expect(teamTaskTone("succeeded")).toBe("success");
    expect(teamTaskTone("failed")).toBe("danger");
    expect(teamTaskTone("verifying")).toBe("accent");
    expect(teamTaskTone("waiting_approval")).toBe("warning");
    expect(teamTaskTone("pending")).toBe("default");
    expect(depTone(undefined)).toBe("default");
    expect(depTone("succeeded")).toBe("success");
    expect(depTone("failed")).toBe("danger");
    expect(depTone("running")).toBe("accent");
    expect(depTone("blocked")).toBe("warning");
  });
});
