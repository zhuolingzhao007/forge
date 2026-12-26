import { describe, expect, test } from "nsh/test";
import {
  CODE_PREVIEW_MARKDOWN,
  CODE_THEMES,
  CODE_THEME_ROWS,
  DEFAULT_CODE_THEME_ID,
  SYNTAX_KEYS,
  buildThemedAppTheme,
  codeThemeById,
  paletteSwatches,
} from "../../src/lib/codeThemes";

describe("code theme presets", () => {
  test("presets have unique ids, cover all syntax keys in both appearances and fill the two-column grid", () => {
    expect(CODE_THEMES[0].id).toBe(DEFAULT_CODE_THEME_ID);
    const ids = CODE_THEMES.map((t) => t.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(CODE_THEMES.length).toBe(8);
    expect(CODE_THEME_ROWS.flat().map((t) => t.id)).toEqual(ids);
    expect(CODE_THEME_ROWS.every((row) => row.length === 2)).toBe(true);
    for (const theme of CODE_THEMES.slice(1)) {
      for (const key of SYNTAX_KEYS) {
        expect(theme.light[key]?.color).toMatch(/^#[0-9a-f]{6}$/);
        expect(theme.dark[key]?.color).toMatch(/^#[0-9a-f]{6}$/);
      }
    }
  });

  test("codeThemeById falls back to the default preset for unknown or missing ids", () => {
    expect(codeThemeById("dracula").label).toBe("Dracula");
    expect(codeThemeById("tokyo-night").id).toBe("tokyo-night");
    expect(codeThemeById("unknown").id).toBe(DEFAULT_CODE_THEME_ID);
    expect(codeThemeById(null).id).toBe(DEFAULT_CODE_THEME_ID);
    expect(codeThemeById(undefined).id).toBe(DEFAULT_CODE_THEME_ID);
  });

  test("paletteSwatches returns appearance-specific colors and none for the default theme", () => {
    const github = codeThemeById("github");
    expect(paletteSwatches(github, false)).toHaveLength(8);
    expect(paletteSwatches(github, true)).toHaveLength(8);
    expect(paletteSwatches(github, false)).toContain("#cf222e");
    expect(paletteSwatches(github, true)).toContain("#ff7b72");
    expect(paletteSwatches(codeThemeById("default"), false)).toEqual([]);
  });

  test("buildThemedAppTheme keeps theme.json tokens and adds light/dark syntax palettes", () => {
    const base = {
      cssVars: {
        theme: { radius: "0.625rem", "font-mono": "Menlo" },
        light: { background: "#f7f8fa", primary: "#18181b" },
        dark: { background: "#09090b", primary: "#fafafa" },
      },
    };
    const built = buildThemedAppTheme(base, codeThemeById("monokai"));
    expect(built.cssVars.theme).toEqual(base.cssVars.theme);
    expect(built.cssVars.light!["background"]).toBe("#f7f8fa");
    expect(built.cssVars.dark!["primary"]).toBe("#fafafa");
    expect((built.cssVars.light as any)["syntax"]["keyword"]["color"]).toBe("#d63384");
    expect((built.cssVars.dark as any)["syntax"]["keyword"]["color"]).toBe("#f92672");
    expect("syntax" in base.cssVars.light).toBe(false);
  });

  test("preview snippet exercises every syntax category", () => {
    expect(CODE_PREVIEW_MARKDOWN.startsWith("```ts\n")).toBe(true);
    expect(CODE_PREVIEW_MARKDOWN).toContain("//");
    expect(CODE_PREVIEW_MARKDOWN).toContain("interface");
    expect(CODE_PREVIEW_MARKDOWN).toContain("return");
    expect(CODE_PREVIEW_MARKDOWN).toContain("`task:");
    expect(CODE_PREVIEW_MARKDOWN).toContain("0");
  });
});
