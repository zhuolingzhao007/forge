import { describe, expect, test } from "nsh/test";
import themeJson from "../../theme.json";

const BRAND = "#8c2b56";

describe("Forge brand color tokens (Burgundy Wine)", () => {
  test("primary actions use one solid Burgundy Wine in both light and dark", () => {
    for (const scheme of [themeJson.cssVars.light, themeJson.cssVars.dark]) {
      expect(scheme.primary).toBe(BRAND);
      expect(scheme["primary-foreground"]).toBe("#ffffff");
      expect(scheme["sidebar-primary"]).toBe(BRAND);
      expect(scheme["sidebar-primary-foreground"]).toBe("#ffffff");
      expect("brand-end" in scheme).toBe(false);
    }
  });

  test("interactive accents, focus rings and tinted surfaces share the burgundy scale", () => {
    const light = themeJson.cssVars.light as Record<string, string>;
    const dark = themeJson.cssVars.dark as Record<string, string>;
    expect(light.accent).toBe(BRAND);
    expect(light.ring).toBe(BRAND);
    expect(light["accent-weak"]).toBe("#f8e8ef");
    expect(light["sidebar-accent"]).toBe(light["accent-weak"]);
    expect(light["sidebar-accent-foreground"]).toBe(BRAND);
    expect(dark.accent).toBe("#ea8ab2");
    expect(dark.ring).toBe("#d66894");
    expect(dark["accent-weak"]).toBe("#3d1d2d");
    expect(dark["sidebar-accent"]).toBe(dark["accent-weak"]);
    expect(dark["sidebar-accent-foreground"]).toBe(dark.accent);
  });

  test("semantic danger and success tones stay distinct from brand burgundy", () => {
    for (const scheme of [themeJson.cssVars.light, themeJson.cssVars.dark]) {
      expect(scheme.danger).not.toBe(BRAND);
      expect(scheme.success).not.toBe(BRAND);
      expect(scheme.warning).not.toBe(BRAND);
    }
  });
});
