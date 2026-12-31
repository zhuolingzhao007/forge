import { t } from "../../src/i18n";
import { describe, expect, test } from "nsh/test";
import {
  DEFAULT_APPROVAL_POLICY_OPTIONS,
  MISSION_CONFIRM_MODE_OPTIONS,
  SANDBOX_TIER_OPTIONS,
  SETTINGS_GROUP_ORDER,
  SETTINGS_SECTIONS,
  contextSavedRatio,
  filterSettingsSections,
  formatBytes,
  groupSettingsSections,
  isSettingsSectionId,
  parseArgsLines,
  parseEnvLines,
  validateMcpImportJson,
  validateMcpServerInput,
} from "../../src/lib/settings";

describe("settings section metadata and search", () => {
  test("has thirteen unique sections across the four ordered groups", () => {
    expect(SETTINGS_SECTIONS.length).toBe(13);
    const ids = SETTINGS_SECTIONS.map((s) => s.id);
    expect(new Set(ids).size).toBe(13);
    const groups = groupSettingsSections(SETTINGS_SECTIONS);
    expect(groups.map((g) => g.group)).toEqual(SETTINGS_GROUP_ORDER);
    expect(groups.every((g) => g.items.length > 0)).toBe(true);
  });

  test("filterSettingsSections matches Chinese labels and English keywords case-insensitively", () => {
    expect(filterSettingsSections("").length).toBe(13);
    expect(filterSettingsSections("   ").length).toBe(13);
    const mcp = filterSettingsSections("MCP");
    expect(mcp.length).toBeGreaterThanOrEqual(1);
    expect(mcp.some((s) => s.id === "mcp")).toBe(true);
    expect(filterSettingsSections("sandbox")[0].id).toBe("permissions");
    expect(filterSettingsSections("沙箱")[0].id).toBe("permissions");
    expect(filterSettingsSections("跟随系统").some((s) => s.id === "general")).toBe(true);
    expect(filterSettingsSections("代码主题")[0].id).toBe("general");
    expect(filterSettingsSections("syntax")[0].id).toBe("general");
    expect(filterSettingsSections("skills").some((s) => s.id === "skills")).toBe(true);
    expect(filterSettingsSections("不存在的设置词xyz")).toEqual([]);
    expect(groupSettingsSections(filterSettingsSections("沙箱")).map((g) => t(g.group))).toEqual(["基础"]);
    expect(isSettingsSectionId("mcp")).toBe(true);
    expect(isSettingsSectionId("bogus")).toBe(false);
  });
});

describe("settings formatters and validators", () => {
  test("formatBytes formats byte magnitudes and guards bad input", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(2048)).toBe("2.0 KB");
    expect(formatBytes(20 * 1024)).toBe("20 KB");
    expect(formatBytes(5 * 1024 * 1024)).toBe("5.0 MB");
    expect(formatBytes(1.5 * 1024 * 1024 * 1024)).toBe("1.50 GB");
    expect(formatBytes(-10)).toBe("0 B");
    expect(formatBytes(Number.NaN)).toBe("0 B");
  });

  test("contextSavedRatio computes savings or em-dash when empty", () => {
    expect(contextSavedRatio(0, 0)).toBe("—");
    expect(contextSavedRatio(10_000, 1_500)).toBe("85%");
    expect(contextSavedRatio(10_000, 20_000)).toBe("0%");
  });

  test("parseArgsLines trims lines and keeps inner spaces", () => {
    expect(parseArgsLines(" -y \n\n@scope/pkg\n./dir with space \n")).toEqual(["-y", "@scope/pkg", "./dir with space"]);
    expect(parseArgsLines("")).toEqual([]);
  });

  test("parseEnvLines parses KEY=VALUE with '=' in values and rejects malformed lines", () => {
    expect(parseEnvLines("").env).toEqual({});
    const ok = parseEnvLines("# comment\nAPI_KEY=sk-a=b\nEMPTY=\n");
    expect(ok.error).toBeUndefined();
    expect(ok.env).toEqual({ API_KEY: "sk-a=b", EMPTY: "" });
    expect(parseEnvLines("NOEQUALS").error).toBeDefined();
    expect(parseEnvLines("1BAD=x").error).toBeDefined();
    expect(parseEnvLines("A=1\nBAD LINE").error).toContain("第 2 行");
  });

  test("validateMcpServerInput enforces name, command and project scope constraints", () => {
    const base = { name: "fs", command: "npx", scope: "global", hasProject: false };
    expect(validateMcpServerInput(base)).toBeNull();
    expect(validateMcpServerInput({ ...base, scope: "project" })).not.toBeNull();
    expect(validateMcpServerInput({ ...base, scope: "project", hasProject: true })).toBeNull();
    expect(validateMcpServerInput({ ...base, name: " " })).not.toBeNull();
    expect(validateMcpServerInput({ ...base, name: "a/b" })).not.toBeNull();
    expect(validateMcpServerInput({ ...base, command: "  " })).not.toBeNull();
  });

  test("validateMcpImportJson accepts mcpServers and bare maps, rejects url-only and bad entries", () => {
    const wrapped = validateMcpImportJson('{"mcpServers":{"a":{"command":"npx","args":["-y","pkg"]},"b":{"command":"uvx"}}}');
    expect(wrapped.ok).toBe(true);
    if (wrapped.ok) expect(wrapped.names).toEqual(["a", "b"]);

    const bare = validateMcpImportJson('{"srv":{"command":"node"}}');
    expect(bare.ok).toBe(true);

    // macOS smart quotes from multiline NSTextView or rich-text docs are tolerated.
    const curly = validateMcpImportJson('{“mcpServers”:{“a”:{“command”:“npx”}}}');
    expect(curly.ok).toBe(true);
    if (curly.ok) expect(curly.names).toEqual(["a"]);

    expect(validateMcpImportJson("").ok).toBe(false);
    expect(validateMcpImportJson("{bad json").ok).toBe(false);
    expect(validateMcpImportJson("[]").ok).toBe(false);
    expect(validateMcpImportJson("{}").ok).toBe(false);
    expect(validateMcpImportJson('{"mcpServers":{"ok":{"command":"x"},"remote":{"url":"https://x"}}}').ok).toBe(false);
    const urlErr = validateMcpImportJson('{"remote":{"url":"https://x"}}');
    expect(urlErr.ok).toBe(false);
    if (!urlErr.ok) expect(urlErr.error).toContain("stdio");
    expect(validateMcpImportJson('{"a/b":{"command":"x"}}').ok).toBe(false);
    expect(validateMcpImportJson('{"mcpServers":[]}').ok).toBe(false);
  });

  test("choice option values match backend enums", () => {
    expect(DEFAULT_APPROVAL_POLICY_OPTIONS.map((o) => o.value)).toEqual(["allow", "ask", "readonly"]);
    expect(SANDBOX_TIER_OPTIONS.map((o) => o.value)).toEqual(["workspace", "strict", "off"]);
    expect(MISSION_CONFIRM_MODE_OPTIONS.map((o) => o.value)).toEqual(["key", "auto", "strict"]);
  });
});
